use super::*;

fn scrim_image() -> Image {
    let w = 256u32;
    let mut data = vec![0u8; (w * 4) as usize];
    for x in 0..w {
        let t = x as f32 / (w - 1) as f32;
        let a = ((1.0 - t).powf(1.65) * 242.0).round().clamp(0.0, 255.0) as u8;
        let off = (x * 4) as usize;
        data[off] = 7;
        data[off + 1] = 11;
        data[off + 2] = 18;
        data[off + 3] = a;
    }
    Image::new(
        bevy::render::render_resource::Extent3d { width: w, height: 1, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        data,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    )
}

fn spawn_left_scrim(parent: &mut ChildSpawnerCommands, scrim: Handle<Image>, width_pct: f32) {
    parent.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            bottom: Val::Px(0.0),
            width: Val::Percent(width_pct),
            ..default()
        },
        ImageNode::new(scrim).with_mode(NodeImageMode::Stretch),
        ZIndex(0),
    ));
}

#[allow(clippy::too_many_arguments)]
pub fn enter_menu(
    mut commands: Commands,
    d: Res<MenuDef>,
    fonts: Res<UiFonts>,
    assets: Res<MenuAssets>,
    tiles: Res<picker::TileImages>,
    menu: Res<MenuState>,
    root_res: Option<Res<AssetRoot>>,
    mut font_assets: Option<ResMut<Assets<Font>>>,
    mut img_assets: Option<ResMut<Assets<Image>>>,
    lib: Option<Res<ModelLibrary>>,
    world_mats: Option<Res<Assets<WorldMat>>>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    if let Ok(mut win) = windows.single_mut() {
        win.title = d.title.clone();
    }
    let fs = d.font_size as f32;
    let display_font = root_res
        .as_ref()
        .and_then(|r| font_assets.as_deref_mut().and_then(|fa| load_display_font(&r.0, fa)));
    let scrim_h = img_assets
        .as_deref_mut()
        .map(|ia| ia.add(scrim_image()))
        .unwrap_or_default();
    let preview_tex = if lib.is_some() && world_mats.is_some() {
        img_assets.as_deref_mut().map(|ia| {
            let preview_image = ia.add(Image::new_target_texture(
                560,
                480,
                bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                None,
            ));
            let lit = ia.add(look::lit_image(&[]));
            let cam_pos = Vec3::new(0.0, 0.45, 1.55);
            let cam_focus = Vec3::new(0.0, 0.25, 0.0);
            commands.spawn((
                Camera3d::default(),
                Camera {
                    order: -1,
                    clear_color: ClearColorConfig::Custom(Color::NONE),
                    is_active: menu.screen == MenuScreen::Wildlife,
                    ..default()
                },
                RenderTarget::Image(preview_image.clone().into()),
                Hdr,
                Tonemapping::AgX,
                Exposure { ev100: 6.2 },
                Msaa::Off,
                Transform::from_translation(cam_pos).looking_at(cam_focus, Vec3::Y),
                WildlifePreviewCam,
                DespawnOnExit(AppState::Menu),
            ));
            commands.spawn((
                DirectionalLight {
                    illuminance: 2200.0,
                    color: Color::srgb(0.96, 0.88, 0.74),
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_xyz(2.0, 3.0, 2.5).looking_at(Vec3::ZERO, Vec3::Y),
                DespawnOnExit(AppState::Menu),
            ));
            commands.spawn((
                DirectionalLight {
                    illuminance: 1200.0,
                    color: Color::srgb(0.45, 0.68, 1.0),
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_xyz(-2.2, 1.8, -2.0).looking_at(Vec3::ZERO, Vec3::Y),
                DespawnOnExit(AppState::Menu),
            ));
            commands.spawn((
                DirectionalLight {
                    illuminance: 420.0,
                    color: Color::srgb(0.55, 0.65, 0.85),
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_xyz(-1.5, 0.5, 2.2).looking_at(Vec3::ZERO, Vec3::Y),
                DespawnOnExit(AppState::Menu),
            ));
            let mut table = Table::default();
            table.lit = lit;
            commands.insert_resource(WildlifePreview {
                species: String::new(),
                model_key: String::new(),
                root: None,
                joints: Vec::new(),
                model: None,
                clip: 0,
                pose: Vec::new(),
                table,
                preview_image: preview_image.clone(),
                cam_focus,
                cam_pos,
            });
            preview_image
        })
    } else {
        None
    };
    let serif = |px: f32| match &display_font {
        Some(h) => TextFont { font: FontSource::Handle(h.clone()), font_size: FontSize::Px(px), ..default() },
        None => fonts.font_bold(px),
    };

    let border_col = Color::srgba_u8(d.panel_border[0], d.panel_border[1], d.panel_border[2], 120);
    let panel_col = Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 228);

    let mut screen_threshold = Entity::PLACEHOLDER;
    let mut screen_territory = Entity::PLACEHOLDER;
    let mut screen_wildlife = Entity::PLACEHOLDER;

    let mut continue_btn = Entity::PLACEHOLDER;
    let mut continue_sub = Entity::PLACEHOLDER;
    let mut nav_rows = [(MenuBtn::Continue, Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); 4];

    let mut back_threshold_btn = Entity::PLACEHOLDER;
    let mut address_box = Entity::PLACEHOLDER;
    let mut address_text = Entity::PLACEHOLDER;
    let mut search_btn = Entity::PLACEHOLDER;
    let mut territory_name = Entity::PLACEHOLDER;
    let mut territory_sub = Entity::PLACEHOLDER;
    let mut territory_char = Entity::PLACEHOLDER;
    let mut territory_ready = Entity::PLACEHOLDER;
    let mut preview_slots = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); MAX_PREVIEW_WILDLIFE];
    let mut status_text = Entity::PLACEHOLDER;
    let mut to_wildlife_btn = Entity::PLACEHOLDER;
    let mut to_wildlife_label = Entity::PLACEHOLDER;

    let mut back_territory_label = Entity::PLACEHOLDER;
    let mut wildlife_count = Entity::PLACEHOLDER;
    let mut species_cards = [(Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER, Entity::PLACEHOLDER); MAX_SPECIES_CARDS];
    let mut name_box = Entity::PLACEHOLDER;
    let mut name_text = Entity::PLACEHOLDER;
    let mut random_btn = Entity::PLACEHOLDER;
    let mut gender_f_btn = Entity::PLACEHOLDER;
    let mut gender_f_text = Entity::PLACEHOLDER;
    let mut gender_m_btn = Entity::PLACEHOLDER;
    let mut gender_m_text = Entity::PLACEHOLDER;
    let mut bio_line1 = Entity::PLACEHOLDER;
    let mut bio_line2 = Entity::PLACEHOLDER;
    let mut stage_preview = Entity::PLACEHOLDER;
    let mut stage_medallion = Entity::PLACEHOLDER;
    let mut stage_icon = Entity::PLACEHOLDER;
    let mut stage_title = Entity::PLACEHOLDER;
    let mut stage_meta = Entity::PLACEHOLDER;
    let mut play_btn = Entity::PLACEHOLDER;
    let mut play_label = Entity::PLACEHOLDER;

    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                overflow: Overflow::clip(),
                ..default()
            },
            DespawnOnExit(AppState::Menu),
        ))
        .with_children(|root| {
            screen_threshold = root
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        right: Val::Px(0.0),
                        top: Val::Px(0.0),
                        bottom: Val::Px(0.0),
                        display: if menu.screen == MenuScreen::Threshold { Display::Flex } else { Display::None },
                        ..default()
                    },
                    ImageNode::new(assets.title_backdrop.clone()).with_mode(NodeImageMode::Stretch),
                ))
                .with_children(|t| {
                    spawn_left_scrim(t, scrim_h.clone(), 46.0);
                    t.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(56.0),
                            top: Val::Px(64.0),
                            bottom: Val::Px(48.0),
                            width: Val::Px(400.0),
                            flex_direction: FlexDirection::Column,
                            justify_content: JustifyContent::FlexStart,
                            ..default()
                        },
                        ZIndex(2),
                    ))
                    .with_children(|col| {
                        col.spawn(Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(2.0),
                            margin: UiRect::bottom(Val::Px(14.0)),
                            ..default()
                        })
                        .with_children(|hdr| {
                            hdr.spawn((Text::new("HIDDEN"), serif(48.0), TextColor(COL_TITLE)));
                            hdr.spawn((Text::new("KINGDOM"), serif(48.0), TextColor(COL_TITLE)));
                        });

                        col.spawn((
                            Node {
                                width: Val::Px(52.0),
                                height: Val::Px(1.5),
                                margin: UiRect::bottom(Val::Px(10.0)),
                                ..default()
                            },
                            BackgroundColor(COL_GOLD),
                        ));
                        col.spawn((
                            Text::new("NOCTURNAL URBAN WILDLIFE"),
                            fonts.font_regular(11.5),
                            TextColor(COL_MUTED),
                            Node { margin: UiRect::bottom(Val::Px(44.0)), ..default() },
                        ));

                        let nav_items: [(usize, MenuBtn, &str, bool); 4] = [
                            (0, MenuBtn::Continue, "Continue", true),
                            (1, MenuBtn::NewTerritory, "New Neighbourhood", false),
                            (2, MenuBtn::Settings, "Settings", false),
                            (3, MenuBtn::Quit, "Quit", false),
                        ];
                        for (slot_idx, btn_kind, label, has_sub) in nav_items {
                            let top_margin = if btn_kind == MenuBtn::Settings { 20.0 } else { 0.0 };
                            let mut bar_e = Entity::PLACEHOLDER;
                            let mut lbl_e = Entity::PLACEHOLDER;
                            let row_e = col
                                .spawn((
                                    Node {
                                        flex_direction: FlexDirection::Row,
                                        align_items: AlignItems::Center,
                                        column_gap: Val::Px(14.0),
                                        padding: UiRect::axes(Val::Px(6.0), Val::Px(8.0)),
                                        margin: UiRect::top(Val::Px(top_margin)),
                                        display: if btn_kind == MenuBtn::Continue && menu.resumable.is_none() {
                                            Display::None
                                        } else {
                                            Display::Flex
                                        },
                                        ..default()
                                    },
                                    btn_kind,
                                ))
                                .with_children(|r| {
                                    bar_e = r
                                        .spawn((
                                            Node {
                                                width: Val::Px(3.0),
                                                height: Val::Px(if has_sub { 34.0 } else { 22.0 }),
                                                border_radius: BorderRadius::MAX,
                                                ..default()
                                            },
                                            BackgroundColor(if btn_kind == MenuBtn::Continue || btn_kind == MenuBtn::NewTerritory {
                                                COL_GOLD
                                            } else {
                                                Color::NONE
                                            }),
                                        ))
                                        .id();
                                    r.spawn(Node {
                                        flex_direction: FlexDirection::Column,
                                        row_gap: Val::Px(2.0),
                                        ..default()
                                    })
                                    .with_children(|txt| {
                                        lbl_e = txt
                                            .spawn((
                                                Text::new(label),
                                                fonts.font_regular(fs + 5.0),
                                                TextColor(COL_PARCHMENT),
                                            ))
                                            .id();
                                        if has_sub {
                                            continue_sub = txt
                                                .spawn((
                                                    Text::new(""),
                                                    TextLayout::no_wrap(),
                                                    fonts.font_regular(fs - 2.5),
                                                    TextColor(COL_MUTED),
                                                ))
                                                .id();
                                        }
                                    });
                                })
                                .id();
                            if btn_kind == MenuBtn::Continue {
                                continue_btn = row_e;
                            }
                            nav_rows[slot_idx] = (btn_kind, row_e, bar_e, lbl_e);
                        }
                    });
                })
                .id();

            screen_territory = root
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        right: Val::Px(0.0),
                        top: Val::Px(0.0),
                        bottom: Val::Px(0.0),
                        overflow: Overflow::clip(),
                        display: if menu.screen == MenuScreen::Territory { Display::Flex } else { Display::None },
                        ..default()
                    },
                    ImageNode::new(assets.territory_backdrop.clone()).with_mode(NodeImageMode::Stretch),
                    BackgroundColor(Color::srgb_u8(14, 21, 32)),
                ))
                .with_children(|terr| {
                    picker::spawn_map_panel(terr, &d, &fonts, tiles.grid.clone(), menu.location.is_some());

                    terr.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(24.0),
                            top: Val::Px(18.0),
                            width: Val::Px(430.0),
                            max_width: Val::Percent(54.0),
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(9.0),
                            padding: UiRect::axes(Val::Px(16.0), Val::Px(14.0)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(10.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(10, 14, 22, 222)),
                        BorderColor::all(border_col),
                        ZIndex(4),
                        TerritoryUiBlocker,
                    ))
                    .with_children(|tl| {
                        tl.spawn(Node {
                            flex_direction: FlexDirection::Row,
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            ..default()
                        })
                        .with_children(|top_row| {
                            top_row
                                .spawn(Node {
                                    flex_direction: FlexDirection::Column,
                                    row_gap: Val::Px(2.0),
                                    ..default()
                                })
                                .with_children(|h| {
                                    h.spawn((Text::new("HIDDEN KINGDOM"), fonts.font_regular(10.5), TextColor(COL_MUTED)));
                                    h.spawn((Text::new("CHOOSE NEIGHBOURHOOD"), serif(24.0), TextColor(COL_TITLE)));
                                });

                            back_threshold_btn = top_row
                                .spawn((
                                    Node {
                                        flex_direction: FlexDirection::Row,
                                        align_items: AlignItems::Center,
                                        column_gap: Val::Px(5.0),
                                        padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)),
                                        border: UiRect::all(Val::Px(1.0)),
                                        border_radius: BorderRadius::all(Val::Px(6.0)),
                                        ..default()
                                    },
                                    BackgroundColor(Color::srgba_u8(20, 28, 40, 210)),
                                    BorderColor::all(border_col),
                                    MenuBtn::BackToThreshold,
                                ))
                                .with_children(|b| {
                                    spawn_icon(b, &fonts, "back", 12.0, COL_MUTED);
                                    b.spawn((Text::new("Back"), fonts.font_regular(fs - 2.0), TextColor(COL_PARCHMENT)));
                                })
                                .id();
                        });

                        tl.spawn(Node {
                            width: Val::Percent(100.0),
                            flex_direction: FlexDirection::Row,
                            column_gap: Val::Px(8.0),
                            align_items: AlignItems::Stretch,
                            ..default()
                        })
                        .with_children(|sr| {
                            address_box = sr
                                .spawn((
                                    Node {
                                        flex_grow: 1.0,
                                        min_width: Val::Px(0.0),
                                        flex_direction: FlexDirection::Row,
                                        align_items: AlignItems::Center,
                                        column_gap: Val::Px(8.0),
                                        padding: UiRect::axes(Val::Px(11.0), Val::Px(8.0)),
                                        border: UiRect::all(Val::Px(1.0)),
                                        border_radius: BorderRadius::all(Val::Px(7.0)),
                                        overflow: Overflow::clip_x(),
                                        ..default()
                                    },
                                    BackgroundColor(Color::srgb_u8(16, 22, 34)),
                                    BorderColor::all(border_col),
                                    MenuBtn::AddressInput,
                                ))
                                .with_children(|inp| {
                                    spawn_icon(inp, &fonts, "search", 14.0, COL_MUTED);
                                    address_text = inp
                                        .spawn((
                                            Text::new("Search address or place…"),
                                            TextLayout::no_wrap(),
                                            fonts.font_regular(fs - 1.0),
                                            TextColor(COL_MUTED),
                                        ))
                                        .id();
                                })
                                .id();

                            search_btn = sr
                                .spawn((
                                    Node {
                                        flex_direction: FlexDirection::Row,
                                        align_items: AlignItems::Center,
                                        justify_content: JustifyContent::Center,
                                        padding: UiRect::axes(Val::Px(13.0), Val::Px(8.0)),
                                        border: UiRect::all(Val::Px(1.0)),
                                        border_radius: BorderRadius::all(Val::Px(7.0)),
                                        flex_shrink: 0.0,
                                        ..default()
                                    },
                                    BackgroundColor(Color::srgb_u8(d.button[0], d.button[1], d.button[2])),
                                    BorderColor::all(border_col),
                                    MenuBtn::Search,
                                ))
                                .with_children(|b| {
                                    b.spawn((Text::new("Find"), fonts.font_bold(fs - 1.5), TextColor(COL_PARCHMENT)));
                                })
                                .id();
                        });

                        status_text = tl
                            .spawn((
                                Text::new(""),
                                fonts.font_regular((fs - 2.5).max(11.5)),
                                TextColor(COL_GOLD),
                            ))
                            .id();
                    });

                    terr.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            right: Val::Px(18.0),
                            top: Val::Px(18.0),
                            bottom: Val::Px(18.0),
                            width: Val::Px(340.0),
                            max_width: Val::Percent(36.0),
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(12.0),
                            padding: UiRect::axes(Val::Px(22.0), Val::Px(20.0)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(10.0)),
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        BackgroundColor(panel_col),
                        BorderColor::all(border_col),
                        ZIndex(4),
                        TerritoryUiBlocker,
                    ))
                    .with_children(|rail| {
                        rail.spawn(Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(4.0),
                            padding: UiRect::bottom(Val::Px(12.0)),
                            border: UiRect::bottom(Val::Px(1.0)),
                            ..default()
                        })
                        .with_children(|hdr| {
                            hdr.spawn((Text::new("SELECTED NEIGHBOURHOOD"), fonts.font_regular(11.0), TextColor(COL_MUTED)));
                            territory_name = hdr
                                .spawn((
                                    Text::new(""),
                                    serif(24.0),
                                    TextColor(COL_PARCHMENT),
                                ))
                                .id();
                            territory_sub = hdr
                                .spawn((
                                    Text::new(""),
                                    fonts.font_regular(fs - 1.5),
                                    TextColor(COL_MUTED),
                                ))
                                .id();
                        });

                        rail.spawn((
                            Node {
                                flex_direction: FlexDirection::Column,
                                row_gap: Val::Px(6.0),
                                padding: UiRect::bottom(Val::Px(12.0)),
                                border: UiRect::bottom(Val::Px(1.0)),
                                ..default()
                            },
                            BorderColor::all(COL_DIVIDER),
                        ))
                        .with_children(|meta| {
                            territory_ready = meta
                                .spawn((
                                    Text::new("500 × 500 m · 25 ha"),
                                    fonts.font_bold(12.5),
                                    TextColor(COL_GOLD),
                                ))
                                .id();
                            territory_char = meta
                                .spawn((
                                    Text::new(""),
                                    fonts.font_regular(fs - 2.0),
                                    TextColor(COL_MUTED),
                                ))
                                .id();
                        });

                        rail.spawn(Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(10.0),
                            flex_grow: 1.0,
                            min_height: Val::Px(0.0),
                            ..default()
                        })
                        .with_children(|wl| {
                            wl.spawn((Text::new("NATIVE WILDLIFE"), fonts.font_regular(11.5), TextColor(COL_MUTED)));
                            wl.spawn(Node {
                                width: Val::Percent(100.0),
                                flex_direction: FlexDirection::Row,
                                flex_wrap: FlexWrap::Wrap,
                                row_gap: Val::Px(8.0),
                                column_gap: Val::Px(8.0),
                                ..default()
                            })
                            .with_children(|grid| {
                                for slot in &mut preview_slots {
                                    let mut icon_e = Entity::PLACEHOLDER;
                                    let mut lbl_e = Entity::PLACEHOLDER;
                                    let card_e = grid
                                        .spawn((
                                            Node {
                                                width: Val::Px(90.0),
                                                flex_direction: FlexDirection::Column,
                                                align_items: AlignItems::Center,
                                                row_gap: Val::Px(5.0),
                                                padding: UiRect::axes(Val::Px(6.0), Val::Px(8.0)),
                                                border: UiRect::all(Val::Px(1.0)),
                                                border_radius: BorderRadius::all(Val::Px(7.0)),
                                                display: Display::None,
                                                ..default()
                                            },
                                            BackgroundColor(Color::srgba_u8(18, 25, 38, 200)),
                                            BorderColor::all(Color::srgba_u8(96, 112, 134, 72)),
                                        ))
                                        .with_children(|c| {
                                            icon_e = c
                                                .spawn((
                                                    ImageNode::new(fonts.icon("species_red_fox").unwrap_or_default()).with_color(COL_PARCHMENT),
                                                    Node { width: Val::Px(28.0), height: Val::Px(28.0), ..default() },
                                                ))
                                                .id();
                                            lbl_e = c
                                                .spawn((
                                                    Text::new(""),
                                                    fonts.font_regular(11.5),
                                                    TextColor(COL_MUTED),
                                                    TextLayout::justify(Justify::Center),
                                                ))
                                                .id();
                                        })
                                        .id();
                                    *slot = (card_e, icon_e, lbl_e);
                                }
                            });
                        });

                        to_wildlife_btn = rail
                            .spawn((
                                Node {
                                    width: Val::Percent(100.0),
                                    flex_direction: FlexDirection::Row,
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    padding: UiRect::axes(Val::Px(18.0), Val::Px(13.0)),
                                    border: UiRect::all(Val::Px(1.0)),
                                    border_radius: BorderRadius::all(Val::Px(7.0)),
                                    flex_shrink: 0.0,
                                    ..default()
                                },
                                BackgroundColor(Color::srgb_u8(d.button_primary[0], d.button_primary[1], d.button_primary[2])),
                                BorderColor::all(COL_GOLD),
                                MenuBtn::ToWildlife,
                            ))
                            .with_children(|b| {
                                to_wildlife_label = b
                                    .spawn((
                                        Text::new("Scout Wildlife  →"),
                                        fonts.font_bold(fs),
                                        TextColor(COL_DARK_INK),
                                    ))
                                    .id();
                            })
                            .id();
                    });
                })
                .id();

            screen_wildlife = root
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        right: Val::Px(0.0),
                        top: Val::Px(0.0),
                        bottom: Val::Px(0.0),
                        overflow: Overflow::clip(),
                        display: if menu.screen == MenuScreen::Wildlife { Display::Flex } else { Display::None },
                        ..default()
                    },
                    ImageNode::new(assets.title_backdrop.clone()).with_mode(NodeImageMode::Stretch),
                ))
                .with_children(|wl| {
                    wl.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            right: Val::Px(0.0),
                            top: Val::Px(0.0),
                            bottom: Val::Px(0.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgba_u8(7, 11, 18, 172)),
                        ZIndex(0),
                    ));
                    spawn_left_scrim(wl, scrim_h, 44.0);

                    wl.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            top: Val::Px(0.0),
                            bottom: Val::Px(0.0),
                            width: Val::Px(390.0),
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(12.0),
                            padding: UiRect::axes(Val::Px(32.0), Val::Px(24.0)),
                            ..default()
                        },
                        ZIndex(2),
                    ))
                    .with_children(|rail| {
                        rail
                            .spawn((
                                Node {
                                    flex_direction: FlexDirection::Row,
                                    align_items: AlignItems::Center,
                                    column_gap: Val::Px(6.0),
                                    padding: UiRect::vertical(Val::Px(4.0)),
                                    flex_shrink: 0.0,
                                    ..default()
                                },
                                MenuBtn::BackToTerritory,
                            ))
                            .with_children(|b| {
                                spawn_icon(b, &fonts, "back", 12.0, COL_MUTED);
                                back_territory_label = b
                                    .spawn((
                                        Text::new("Neighbourhood"),
                                        fonts.font_regular(fs - 2.0),
                                        TextColor(COL_MUTED),
                                    ))
                                    .id();
                            });

                        rail.spawn((
                            Node {
                                flex_direction: FlexDirection::Row,
                                justify_content: JustifyContent::SpaceBetween,
                                align_items: AlignItems::Baseline,
                                padding: UiRect::bottom(Val::Px(8.0)),
                                border: UiRect::bottom(Val::Px(1.0)),
                                flex_shrink: 0.0,
                                ..default()
                            },
                            BorderColor::all(COL_DIVIDER),
                        ))
                        .with_children(|hdr| {
                            hdr.spawn((Text::new("NATIVE WILDLIFE"), serif(24.0), TextColor(COL_TITLE)));
                            wildlife_count = hdr.spawn((Text::new(""), fonts.font_regular(12.0), TextColor(COL_MUTED))).id();
                        });

                        rail.spawn((
                            Node {
                                width: Val::Percent(100.0),
                                flex_grow: 1.0,
                                flex_shrink: 1.0,
                                flex_basis: Val::Px(0.0),
                                min_height: Val::Px(0.0),
                                flex_direction: FlexDirection::Column,
                                row_gap: Val::Px(2.0),
                                overflow: Overflow::scroll_y(),
                                ..default()
                            },
                            ScrollPosition::default(),
                            SpeciesScroll,
                        ))
                        .with_children(|list| {
                            for (idx, slot) in species_cards.iter_mut().enumerate() {
                                let mut bar_e = Entity::PLACEHOLDER;
                                let mut icon_e = Entity::PLACEHOLDER;
                                let mut name_e = Entity::PLACEHOLDER;
                                let row_e = list
                                    .spawn((
                                        Node {
                                            width: Val::Percent(100.0),
                                            flex_direction: FlexDirection::Row,
                                            align_items: AlignItems::Center,
                                            column_gap: Val::Px(12.0),
                                            padding: UiRect::axes(Val::Px(8.0), Val::Px(8.0)),
                                            border_radius: BorderRadius::all(Val::Px(6.0)),
                                            display: Display::None,
                                            flex_shrink: 0.0,
                                            ..default()
                                        },
                                        BackgroundColor(Color::NONE),
                                        SpeciesCardBtn(idx),
                                    ))
                                    .with_children(|c| {
                                        bar_e = c
                                            .spawn((
                                                Node {
                                                    width: Val::Px(3.0),
                                                    height: Val::Px(22.0),
                                                    border_radius: BorderRadius::MAX,
                                                    flex_shrink: 0.0,
                                                    ..default()
                                                },
                                                BackgroundColor(Color::NONE),
                                            ))
                                            .id();
                                        icon_e = c
                                            .spawn((
                                                ImageNode::new(fonts.icon("species_red_fox").unwrap_or_default()).with_color(COL_MUTED),
                                                Node { width: Val::Px(26.0), height: Val::Px(26.0), flex_shrink: 0.0, ..default() },
                                            ))
                                            .id();
                                        name_e = c
                                            .spawn((
                                                Text::new(""),
                                                fonts.font_regular(fs),
                                                TextColor(COL_MUTED),
                                            ))
                                            .id();
                                    })
                                    .id();
                                *slot = (row_e, bar_e, icon_e, name_e);
                            }
                        });

                        rail.spawn((
                            Node {
                                width: Val::Percent(100.0),
                                flex_direction: FlexDirection::Column,
                                row_gap: Val::Px(10.0),
                                padding: UiRect::top(Val::Px(12.0)),
                                border: UiRect::top(Val::Px(1.0)),
                                flex_shrink: 0.0,
                                ..default()
                            },
                            BorderColor::all(COL_DIVIDER),
                        ))
                        .with_children(|foot| {
                            foot.spawn(Node {
                                width: Val::Percent(100.0),
                                flex_direction: FlexDirection::Row,
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(8.0),
                                ..default()
                            })
                            .with_children(|id_row| {
                                name_box = id_row
                                    .spawn((
                                        Node {
                                            flex_grow: 1.0,
                                            min_width: Val::Px(0.0),
                                            flex_direction: FlexDirection::Row,
                                            align_items: AlignItems::Center,
                                            column_gap: Val::Px(6.0),
                                            padding: UiRect::axes(Val::Px(8.0), Val::Px(6.0)),
                                            border: UiRect::bottom(Val::Px(1.0)),
                                            overflow: Overflow::clip_x(),
                                            ..default()
                                        },
                                        BackgroundColor(Color::srgba_u8(16, 22, 34, 140)),
                                        BorderColor::all(border_col),
                                        MenuBtn::NameInput,
                                    ))
                                    .with_children(|nb| {
                                        nb.spawn((Text::new("Name:"), fonts.font_regular(fs - 2.0), TextColor(COL_MUTED)));
                                        name_text = nb
                                            .spawn((
                                                Text::new(""),
                                                TextLayout::no_wrap(),
                                                fonts.font_bold(fs - 1.0),
                                                TextColor(COL_PARCHMENT),
                                            ))
                                            .id();
                                    })
                                    .id();

                                random_btn = id_row
                                    .spawn((
                                        Node {
                                            padding: UiRect::all(Val::Px(7.0)),
                                            border: UiRect::all(Val::Px(1.0)),
                                            border_radius: BorderRadius::all(Val::Px(6.0)),
                                            ..default()
                                        },
                                        BackgroundColor(Color::srgba_u8(24, 32, 46, 180)),
                                        BorderColor::all(border_col),
                                        MenuBtn::RandomName,
                                    ))
                                    .with_children(|b| {
                                        if spawn_icon(b, &fonts, "pick", 13.0, COL_MUTED).is_none() {
                                            b.spawn((Text::new("↻"), fonts.font_bold(fs - 1.5), TextColor(COL_MUTED)));
                                        }
                                    })
                                    .id();

                                id_row
                                    .spawn(Node {
                                        flex_direction: FlexDirection::Row,
                                        align_items: AlignItems::Center,
                                        column_gap: Val::Px(4.0),
                                        flex_shrink: 0.0,
                                        ..default()
                                    })
                                    .with_children(|g| {
                                        gender_f_btn = g
                                            .spawn((
                                                Node {
                                                    padding: UiRect::axes(Val::Px(7.0), Val::Px(5.0)),
                                                    border_radius: BorderRadius::all(Val::Px(5.0)),
                                                    ..default()
                                                },
                                                BackgroundColor(Color::NONE),
                                                MenuBtn::GenderFemale,
                                            ))
                                            .with_children(|gf| {
                                                gender_f_text = gf.spawn((Text::new("Female"), fonts.font_regular(fs - 2.5), TextColor(COL_PARCHMENT))).id();
                                            })
                                            .id();
                                        g.spawn((Text::new("/"), fonts.font_regular(fs - 2.5), TextColor(COL_MUTED)));
                                        gender_m_btn = g
                                            .spawn((
                                                Node {
                                                    padding: UiRect::axes(Val::Px(7.0), Val::Px(5.0)),
                                                    border_radius: BorderRadius::all(Val::Px(5.0)),
                                                    ..default()
                                                },
                                                BackgroundColor(Color::NONE),
                                                MenuBtn::GenderMale,
                                            ))
                                            .with_children(|gm| {
                                                gender_m_text = gm.spawn((Text::new("Male"), fonts.font_regular(fs - 2.5), TextColor(COL_MUTED))).id();
                                            })
                                            .id();
                                    });
                            });

                            foot.spawn(Node {
                                flex_direction: FlexDirection::Column,
                                row_gap: Val::Px(3.0),
                                ..default()
                            })
                            .with_children(|bio| {
                                bio_line1 = bio.spawn((Text::new(""), fonts.font_regular(12.5), TextColor(COL_MUTED))).id();
                                bio_line2 = bio.spawn((Text::new(""), fonts.font_regular(12.5), TextColor(COL_MUTED))).id();
                            });

                            play_btn = foot
                                .spawn((
                                    Node {
                                        width: Val::Percent(100.0),
                                        flex_direction: FlexDirection::Row,
                                        justify_content: JustifyContent::Center,
                                        align_items: AlignItems::Center,
                                        padding: UiRect::axes(Val::Px(18.0), Val::Px(12.0)),
                                        border: UiRect::all(Val::Px(1.0)),
                                        border_radius: BorderRadius::all(Val::Px(7.0)),
                                        ..default()
                                    },
                                    BackgroundColor(Color::srgb_u8(240, 232, 214)),
                                    BorderColor::all(COL_GOLD),
                                    MenuBtn::Play,
                                ))
                                .with_children(|b| {
                                    play_label = b.spawn((Text::new("Enter Night  →"), fonts.font_bold(fs), TextColor(COL_DARK_INK))).id();
                                })
                                .id();
                        });
                    });

                    wl.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(420.0),
                            right: Val::Px(48.0),
                            top: Val::Px(24.0),
                            bottom: Val::Px(28.0),
                            flex_direction: FlexDirection::Column,
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            row_gap: Val::Px(10.0),
                            ..default()
                        },
                        ZIndex(1),
                    ))
                    .with_children(|stage| {
                        stage_preview = stage
                            .spawn((
                                ImageNode::new(preview_tex.clone().unwrap_or_default()),
                                Node {
                                    width: Val::Px(420.0),
                                    height: Val::Px(360.0),
                                    display: Display::None,
                                    ..default()
                                },
                            ))
                            .id();
                        stage_medallion = stage
                            .spawn((
                                Node {
                                    width: Val::Px(230.0),
                                    height: Val::Px(230.0),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    border: UiRect::all(Val::Px(1.0)),
                                    border_radius: BorderRadius::MAX,
                                    ..default()
                                },
                                BackgroundColor(Color::srgba_u8(12, 18, 28, 175)),
                                BorderColor::all(Color::srgba_u8(232, 198, 124, 90)),
                            ))
                            .with_children(|med| {
                                stage_icon = med
                                    .spawn((
                                        ImageNode::new(fonts.icon("species_red_fox").unwrap_or_default()).with_color(COL_TITLE),
                                        Node { width: Val::Px(148.0), height: Val::Px(148.0), ..default() },
                                    ))
                                    .id();
                            })
                            .id();

                        stage_title = stage.spawn((Text::new("RED FOX"), serif(26.0), TextColor(COL_TITLE))).id();
                        stage_meta = stage.spawn((Text::new(""), fonts.font_regular(13.0), TextColor(COL_PARCHMENT))).id();
                    });
                })
                .id();
        });

    commands.insert_resource(MenuUiHandles {
        screen_threshold,
        screen_territory,
        screen_wildlife,
        continue_btn,
        continue_sub,
        nav_rows,
        back_threshold_btn,
        address_box,
        address_text,
        search_btn,
        territory_name,
        territory_sub,
        territory_char,
        territory_ready,
        preview_slots,
        status_text,
        to_wildlife_btn,
        to_wildlife_label,
        back_territory_label,
        wildlife_count,
        species_cards,
        name_box,
        name_text,
        random_btn,
        gender_f_btn,
        gender_f_text,
        gender_m_btn,
        gender_m_text,
        bio_line1,
        bio_line2,
        stage_preview,
        stage_medallion,
        stage_icon,
        stage_title,
        stage_meta,
        play_btn,
        play_label,
    });
}

