use super::def::MenuDef;
use super::tiles::{self, Fetcher, Key};
use super::{place_head_and_sub, MenuField, MenuScreen, MenuState};
use crate::ui::{UiFonts, COL_MUTED};
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub const WATER_WARN_SHARE: f64 = 0.75;

pub struct Pick {
    pub centre: [f64; 2],
    pub pin: [f64; 2],
    pub z: u32,
    pub found: Arc<Mutex<Option<Result<sources::geocode::Resolution, String>>>>,
    pub water_share: Option<f64>,
    drag: Option<DragState>,
    last_click: Option<(f64, Vec2)>,
    scroll_acc: f32,
}

#[derive(Clone, Copy)]
struct DragState {
    on_box: bool,
    start: Vec2,
    last: Vec2,
    moved: bool,
}

impl Pick {
    pub fn new(d: &MenuDef) -> Pick {
        let (x, y) = map::proj::merc(20.0, 0.0);
        Pick {
            centre: [x, y],
            pin: [x, y],
            z: d.zoom_range[0].max(3),
            found: Arc::default(),
            water_share: None,
            drag: None,
            last_click: None,
            scroll_acc: 0.0,
        }
    }

    pub fn cancel_search(&mut self) {
        self.found = Arc::default();
    }

    pub fn latlon(&self) -> (f64, f64) {
        map::proj::from_merc(self.pin[0], self.pin[1])
    }

    pub fn go(&mut self, lat: f64, lon: f64, d: &MenuDef) {
        let (x, y) = map::proj::merc(lat, lon);
        self.centre = [x, y];
        self.pin = [x, y];
        if self.z < d.zoom {
            self.z = d.zoom;
        }
    }

    pub fn m_per_px(&self, d: &MenuDef) -> f64 {
        tiles::tile_m(self.z) / d.tile_px
    }

    fn water_share(&self, half_m: f64, tiles_res: &TileImages, images: &Assets<Image>, tile_px: f64) -> Option<f64> {
        const N: usize = 24;
        let t = tiles::tile_m(self.z);
        let half_world = tiles::world_m() / 2.0;
        let (mut water, mut seen) = (0usize, 0usize);
        for iy in 0..N {
            for ix in 0..N {
                let x = self.pin[0] + ((ix as f64 + 0.5) / N as f64 - 0.5) * 2.0 * half_m;
                let y = self.pin[1] + ((iy as f64 + 0.5) / N as f64 - 0.5) * 2.0 * half_m;
                let key = (self.z, ((x + half_world) / t).floor() as u32, ((half_world - y) / t).floor() as u32);
                let Some(im) = tiles_res.images.get(&key).and_then(|h| images.get(h)) else { continue };
                let Some(data) = im.data.as_deref() else { continue };
                let c = tiles::corner(key);
                let (w, h) = (im.width(), im.height());
                let px = ((((x - c[0]) / t) * tile_px) as u32).min(w - 1);
                let py = ((((c[1] - y) / t) * tile_px) as u32).min(h - 1);
                let o = ((py * w + px) * 4) as usize;
                seen += 1;
                if data[o] <= 13 && data[o + 2] >= 34 && data[o + 2] > data[o + 1] {
                    water += 1;
                }
            }
        }
        (seen >= N * N / 2).then(|| water as f64 / seen as f64)
    }
}

#[derive(Component)]
pub struct MapPanel;

#[derive(Component)]
pub struct BoxNode;

#[derive(Component)]
pub struct Tile(pub Key);

#[derive(Component)]
pub struct CoordsText;

#[derive(Component)]
pub struct ScaleBar;

#[derive(Component)]
pub struct ScaleText;

#[derive(Component)]
pub struct BoxTag;

#[derive(Component, Clone, Copy)]
pub enum MapBtn {
    ZoomIn,
    ZoomOut,
    Center,
}

#[derive(Resource)]
pub struct TileImages {
    pub fetcher: Fetcher,
    pub images: BTreeMap<Key, Handle<Image>>,
    pub shown: Vec<Key>,
    pub grid: Handle<Image>,
}

pub fn nice_scale_m(target_m: f64) -> f64 {
    const STEPS: [f64; 10] = [10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 250.0, 500.0, 1000.0, 2000.0];
    STEPS.iter().copied().rev().find(|&m| m <= target_m).unwrap_or(STEPS[0])
}

pub fn parse_latlon(s: &str) -> Option<(f64, f64)> {
    let parts: Vec<&str> = s.trim().split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()).collect();
    if parts.len() != 2 {
        return None;
    }
    let lat: f64 = parts[0].parse().ok()?;
    let lon: f64 = parts[1].parse().ok()?;
    if lat.is_finite() && lon.is_finite() && (-85.05..=85.05).contains(&lat) && (-180.0..=180.0).contains(&lon) {
        Some((lat, lon))
    } else {
        None
    }
}

pub fn clamp_merc(p: [f64; 2]) -> [f64; 2] {
    let lim = tiles::world_m() * 0.5 - 1.0;
    [p[0].clamp(-lim, lim), p[1].clamp(-lim, lim)]
}

pub fn zoom_at(centre: [f64; 2], cursor: Vec2, old_k: f64, new_k: f64) -> [f64; 2] {
    clamp_merc([centre[0] + cursor.x as f64 * (old_k - new_k), centre[1] - cursor.y as f64 * (old_k - new_k)])
}

pub fn scroll_step(acc: &mut f32, scroll: &AccumulatedMouseScroll) -> i64 {
    if scroll.delta.y == 0.0 {
        return 0;
    }
    let delta = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / 24.0,
    };
    *acc = (*acc + delta).clamp(-4.0, 4.0);
    if *acc >= 0.5 {
        *acc -= 1.0;
        1
    } else if *acc <= -0.5 {
        *acc += 1.0;
        -1
    } else {
        0
    }
}

pub fn grid_image(w: u32, h: u32) -> Image {
    let mut data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let major_y = y % 128 == 0;
        let minor_y = y % 32 == 0;
        for x in 0..w {
            let major_x = x % 128 == 0;
            let minor_x = x % 32 == 0;
            let cross = (major_x && (y % 128 <= 4 || y % 128 >= 124)) || (major_y && (x % 128 <= 4 || x % 128 >= 124));
            let c: [u8; 4] = if cross {
                [76, 94, 118, 130]
            } else if major_x || major_y {
                [42, 56, 76, 110]
            } else if minor_x || minor_y {
                [26, 36, 52, 85]
            } else {
                [14, 21, 32, 95]
            };
            let off = ((y * w + x) * 4) as usize;
            data[off..off + 4].copy_from_slice(&c);
        }
    }
    Image::new(
        bevy::render::render_resource::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        data,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    )
}

pub fn spawn_map_panel(parent: &mut ChildSpawnerCommands, d: &MenuDef, fonts: &UiFonts, grid: Handle<Image>, has_pin: bool) {
    let border_col = Color::srgba_u8(d.panel_border[0], d.panel_border[1], d.panel_border[2], 115);
    let b = UiRect::all(Val::Px(1.0));
    parent
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::srgba_u8(10, 15, 24, 138)),
            MapPanel,
        ))
        .with_children(|mp| {
            mp.spawn((
                ImageNode::new(grid).with_mode(NodeImageMode::Stretch),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                ZIndex(-2),
            ));
            let b_col = d.box_colour;
            let col = Color::srgb_u8(b_col[0], b_col[1], b_col[2]);
            let fill = Color::srgba_u8(b_col[0], b_col[1], b_col[2], 22);
            let bar = Val::Px(d.border_px as f32);
            let pin = Val::Px(d.icon_px as f32);
            let halo = Color::srgba_u8(10, 14, 22, 220);
            let halo_w = Val::Px((d.border_px + 2.0) as f32);
            let halo_pin = Val::Px((d.icon_px + 2.0) as f32);
            mp.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    border: UiRect::all(bar),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    display: if has_pin { Display::Flex } else { Display::None },
                    ..default()
                },
                Outline::new(Val::Px(3.0), Val::Px(4.0), Color::srgba_u8(b_col[0], b_col[1], b_col[2], 68)),
                BackgroundColor(fill),
                BorderColor::all(col),
                BoxNode,
            ))
            .with_children(|bx| {
                bx.spawn((Node { position_type: PositionType::Absolute, width: halo_pin, height: halo_w, ..default() }, BackgroundColor(halo)));
                bx.spawn((Node { position_type: PositionType::Absolute, width: halo_w, height: halo_pin, ..default() }, BackgroundColor(halo)));
                bx.spawn((Node { position_type: PositionType::Absolute, width: pin, height: bar, ..default() }, BackgroundColor(col)));
                bx.spawn((Node { position_type: PositionType::Absolute, width: bar, height: pin, ..default() }, BackgroundColor(col)));
                bx.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        top: Val::Px(8.0),
                        right: Val::Px(8.0),
                        padding: UiRect::axes(Val::Px(9.0), Val::Px(4.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(5.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba_u8(10, 14, 22, 228)),
                    BorderColor::all(Color::srgba_u8(b_col[0], b_col[1], b_col[2], 145)),
                ))
                .with_children(|tag| {
                    tag.spawn((Text::new(""), fonts.font_bold((d.font_size * 0.72) as f32), TextColor(col), BoxTag));
                });
            });

            let pill_bg = Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 224);
            mp.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(24.0),
                    bottom: Val::Px(18.0),
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(10.0),
                    ..default()
                },
                ZIndex(3),
            ))
            .with_children(|bot| {
                bot.spawn((
                    Node {
                        flex_direction: FlexDirection::Row,
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(7.0)),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    BackgroundColor(pill_bg),
                    BorderColor::all(border_col),
                ))
                .with_children(|bar_c| {
                    for (idx, (btn, lbl)) in [(MapBtn::ZoomIn, Some("+")), (MapBtn::ZoomOut, Some("−")), (MapBtn::Center, None)].into_iter().enumerate() {
                        bar_c
                            .spawn((
                                Node {
                                    width: Val::Px(32.0),
                                    height: Val::Px(32.0),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    border: if idx > 0 { UiRect::left(Val::Px(1.0)) } else { UiRect::ZERO },
                                    ..default()
                                },
                                BackgroundColor(pill_bg),
                                BorderColor::all(Color::srgba_u8(120, 142, 174, 65)),
                                btn,
                            ))
                            .with_children(|t| match lbl {
                                Some(s) => {
                                    t.spawn((
                                        Text::new(s),
                                        fonts.font_bold((d.font_size * 1.05) as f32),
                                        TextColor(Color::srgb_u8(d.text[0], d.text[1], d.text[2])),
                                    ));
                                }
                                None => {
                                    if crate::ui::spawn_icon(t, fonts, "pin", d.icon_px as f32, Color::srgb_u8(d.text[0], d.text[1], d.text[2])).is_none() {
                                        t.spawn((Text::new("◎"), fonts.font_bold(d.font_size as f32), TextColor(Color::srgb_u8(d.text[0], d.text[1], d.text[2]))));
                                    }
                                }
                            });
                    }
                });

                bot.spawn((
                    Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(10.0),
                        padding: UiRect::axes(Val::Px(11.0), Val::Px(6.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(7.0)),
                        ..default()
                    },
                    BackgroundColor(pill_bg),
                    BorderColor::all(border_col),
                ))
                .with_children(|cp| {
                    cp.spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::FlexStart,
                            row_gap: Val::Px(2.0),
                            padding: UiRect::right(Val::Px(10.0)),
                            border: UiRect::right(Val::Px(1.0)),
                            ..default()
                        },
                        BorderColor::all(Color::srgba_u8(120, 142, 174, 72)),
                    ))
                    .with_children(|sc| {
                        sc.spawn((
                            Text::new("100 m"),
                            fonts.font_mono((d.font_size * 0.72) as f32),
                            TextColor(Color::srgb_u8(d.text[0], d.text[1], d.text[2])),
                            ScaleText,
                        ));
                        sc.spawn((
                            Node {
                                width: Val::Px(64.0),
                                height: Val::Px(3.0),
                                border: UiRect::horizontal(Val::Px(1.5)),
                                ..default()
                            },
                            BackgroundColor(Color::srgb_u8(d.text[0], d.text[1], d.text[2])),
                            BorderColor::all(Color::srgb_u8(d.text[0], d.text[1], d.text[2])),
                            ScaleBar,
                        ));
                    });
                    cp.spawn((
                        Text::new("Click to place neighbourhood  ·  Drag to pan"),
                        fonts.font_regular((d.font_size * 0.78) as f32),
                        TextColor(COL_MUTED),
                        CoordsText,
                    ));
                });
            });
        });
}

fn panel_offset(win: &Window, node: &ComputedNode, at: &UiGlobalTransform) -> Option<Vec2> {
    let p = win.physical_cursor_position()?;
    at.try_inverse().map(|i| i.transform_point2(p) * node.inverse_scale_factor())
}

fn over_panel(win: &Window, node: &ComputedNode, at: &UiGlobalTransform) -> Option<Vec2> {
    let p = win.physical_cursor_position()?;
    if !node.contains_point(*at, p) {
        return None;
    }
    panel_offset(win, node, at)
}

#[derive(SystemParam)]
pub struct PickerInput<'w> {
    time: Res<'w, Time<Real>>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    buttons: Res<'w, ButtonInput<MouseButton>>,
    scroll: Res<'w, AccumulatedMouseScroll>,
    settings: Res<'w, crate::ui::settings::Settings>,
}

#[derive(SystemParam)]
pub struct PickerLabels<'w, 's> {
    scale_bars: Query<'w, 's, &'static mut Node, (With<ScaleBar>, Without<BoxNode>, Without<Tile>)>,
    coords: Query<'w, 's, &'static mut Text, (With<CoordsText>, Without<ScaleText>, Without<BoxTag>)>,
    scale_texts: Query<'w, 's, &'static mut Text, (With<ScaleText>, Without<CoordsText>, Without<BoxTag>)>,
    box_tags: Query<'w, 's, &'static mut Text, (With<BoxTag>, Without<CoordsText>, Without<ScaleText>)>,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update(
    mut commands: Commands,
    d: Res<MenuDef>,
    inp: PickerInput,
    mut menu: ResMut<MenuState>,
    mut tiles_res: ResMut<TileImages>,
    mut images: ResMut<Assets<Image>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    panel: Query<(Entity, &ComputedNode, &UiGlobalTransform), With<MapPanel>>,
    mut map_btns: Query<(&MapBtn, &ComputedNode, &UiGlobalTransform, &mut BackgroundColor), Without<MapPanel>>,
    mut boxes: Query<&mut Node, (With<BoxNode>, Without<Tile>, Without<ScaleBar>)>,
    mut placed: Query<(Entity, &Tile, &mut Node), (Without<BoxNode>, Without<ScaleBar>)>,
    mut lbls: PickerLabels,
    blockers: Query<(&ComputedNode, &UiGlobalTransform), (With<super::TerritoryUiBlocker>, Without<MapPanel>, Without<MapBtn>)>,
) {
    if menu.screen != MenuScreen::Territory {
        return;
    }
    let Ok((panel_e, node, at)) = panel.single() else { return };
    let win = windows.single().ok();
    let modal_blocked = inp.settings.open || inp.settings.closed_frame;
    let phys_cursor = if modal_blocked { None } else { win.and_then(|w| w.physical_cursor_position()) };
    let ui_blocked = phys_cursor.is_some_and(|pt| blockers.iter().any(|(cn, bat)| cn.size.y > 0.0 && cn.contains_point(*bat, pt)));
    let menu = &mut *menu;
    let typing = menu.focused_field != MenuField::None;
    let p = &mut menu.pick;
    let mut k = p.m_per_px(&d);
    let (lat, _) = p.latlon();
    let half_m = d.default_half() / lat.to_radians().cos().max(0.05);
    let cursor = if modal_blocked || ui_blocked { None } else { win.and_then(|w| over_panel(w, node, at)) };
    let now = inp.time.elapsed_secs_f64();
    let mut btn_clicked = false;
    let mut pin_committed: Option<(f64, f64)> = None;

    for (&btn, bn, bat, mut bg) in &mut map_btns {
        let disabled = match btn {
            MapBtn::ZoomIn => p.z >= d.zoom_range[1],
            MapBtn::ZoomOut => p.z <= d.zoom_range[0],
            MapBtn::Center => false,
        };
        let hovered = !disabled && phys_cursor.is_some_and(|pt| bn.contains_point(*bat, pt));
        let want_bg = if disabled {
            Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 140)
        } else if hovered {
            Color::srgba_u8(d.button_hover[0], d.button_hover[1], d.button_hover[2], 240)
        } else {
            Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 228)
        };
        if bg.0 != want_bg {
            bg.0 = want_bg;
        }
        if hovered && inp.buttons.just_pressed(MouseButton::Left) {
            btn_clicked = true;
            match btn {
                MapBtn::ZoomIn => {
                    p.z = (p.z + 1).min(d.zoom_range[1]);
                    k = p.m_per_px(&d);
                }
                MapBtn::ZoomOut => {
                    p.z = p.z.saturating_sub(1).max(d.zoom_range[0]);
                    k = p.m_per_px(&d);
                }
                MapBtn::Center => {
                    p.centre = p.pin;
                }
            }
        }
    }

    if let Some(c) = cursor.filter(|_| !btn_clicked) {
        let m = clamp_merc([p.centre[0] + c.x as f64 * k, p.centre[1] - c.y as f64 * k]);
        if inp.buttons.just_pressed(MouseButton::Left) || inp.buttons.just_pressed(MouseButton::Right) {
            menu.focused_field = MenuField::None;
        }
        if inp.buttons.just_pressed(MouseButton::Left) {
            let is_double = p.last_click.is_some_and(|(t, pos)| now - t <= 0.32 && (c - pos).length() <= 8.0);
            if is_double {
                p.last_click = None;
                p.pin = m;
                let z = (p.z + 1).min(d.zoom_range[1]);
                p.z = z;
                p.centre = m;
                k = p.m_per_px(&d);
                p.drag = None;
                pin_committed = Some(p.latlon());
            } else {
                p.last_click = Some((now, c));
                let hit_half = half_m.max(8.0 * k);
                let on_box = menu.location.is_some()
                    && (m[0] - p.pin[0]).abs() <= hit_half
                    && (m[1] - p.pin[1]).abs() <= hit_half;
                p.drag = Some(DragState { on_box, start: c, last: c, moved: false });
            }
        }
        if inp.buttons.just_pressed(MouseButton::Right) {
            p.pin = m;
            pin_committed = Some(p.latlon());
        }
        let wheel = scroll_step(&mut p.scroll_acc, &inp.scroll);
        if wheel != 0 {
            let z = (p.z as i64 + wheel).clamp(d.zoom_range[0] as i64, d.zoom_range[1] as i64) as u32;
            if z != p.z {
                p.z = z;
                let new_k = p.m_per_px(&d);
                p.centre = zoom_at(p.centre, c, k, new_k);
                k = new_k;
            }
        }
    } else {
        p.scroll_acc = 0.0;
    }

    if !typing && !modal_blocked {
        let zoom_step: i64 = if inp.keys.just_pressed(KeyCode::Equal)
            || inp.keys.just_pressed(KeyCode::NumpadAdd)
            || inp.keys.just_pressed(KeyCode::PageUp)
        {
            1
        } else if inp.keys.just_pressed(KeyCode::Minus)
            || inp.keys.just_pressed(KeyCode::NumpadSubtract)
            || inp.keys.just_pressed(KeyCode::PageDown)
        {
            -1
        } else {
            0
        };
        if zoom_step != 0 {
            let z = (p.z as i64 + zoom_step).clamp(d.zoom_range[0] as i64, d.zoom_range[1] as i64) as u32;
            if z != p.z {
                p.z = z;
                k = p.m_per_px(&d);
            }
        }
        if inp.keys.just_pressed(KeyCode::Home) {
            p.centre = p.pin;
        }
    }

    if let (Some(mut ds), Some(c)) = (p.drag, win.and_then(|w| panel_offset(w, node, at))) {
        if (c - ds.start).length() > 4.0 {
            ds.moved = true;
        }
        if ds.moved {
            let dm = [(c.x - ds.last.x) as f64 * k, -(c.y - ds.last.y) as f64 * k];
            if ds.on_box {
                p.pin = clamp_merc([p.pin[0] + dm[0], p.pin[1] + dm[1]]);
            } else {
                p.centre = clamp_merc([p.centre[0] - dm[0], p.centre[1] - dm[1]]);
            }
        }
        ds.last = c;
        p.drag = Some(ds);
    }

    if !inp.buttons.pressed(MouseButton::Left) {
        if let Some(ds) = p.drag.take() {
            if !ds.moved {
                let m = clamp_merc([p.centre[0] + ds.last.x as f64 * k, p.centre[1] - ds.last.y as f64 * k]);
                p.pin = m;
                pin_committed = Some(p.latlon());
            } else if ds.on_box {
                pin_committed = Some(p.latlon());
            }
        }
    }

    let size = [node.size.x as f64 * node.inverse_scale_factor() as f64, node.size.y as f64 * node.inverse_scale_factor() as f64];
    if !typing && !modal_blocked && (inp.keys.pressed(KeyCode::ShiftLeft) || inp.keys.pressed(KeyCode::ShiftRight)) {
        let step = 2.0 * half_m * d.box_step;
        let mut nudged = false;
        for (key, dx, dy) in [
            (KeyCode::ArrowLeft, -step, 0.0),
            (KeyCode::ArrowRight, step, 0.0),
            (KeyCode::ArrowUp, 0.0, step),
            (KeyCode::ArrowDown, 0.0, -step),
        ] {
            if inp.keys.just_pressed(key) {
                p.pin = clamp_merc([p.pin[0] + dx, p.pin[1] + dy]);
                nudged = true;
            }
        }
        if nudged {
            let lim_x = (size[0] * 0.4 * k).max(half_m);
            let lim_y = (size[1] * 0.4 * k).max(half_m);
            p.centre = clamp_merc([
                p.centre[0].clamp(p.pin[0] - lim_x, p.pin[0] + lim_x),
                p.centre[1].clamp(p.pin[1] - lim_y, p.pin[1] + lim_y),
            ]);
            pin_committed = Some(p.latlon());
        }
    }

    if let Some((plat, plon)) = pin_committed {
        menu.pick.cancel_search();
        let label = format!("{plat:.6}, {plon:.6}");
        menu.address.clone_from(&label);
        menu.set_location(&d, plat, plon, label);
        menu.status.clear();
    }

    let p = &menu.pick;
    let (plat, _) = p.latlon();
    let side_m = d.default_half() * 2.0;
    let want = tiles::cover(p.centre, size, p.z, d.tile_px);
    if want != tiles_res.shown {
        tiles_res.fetcher.want(&want);
        tiles_res.shown = want.clone();
    }
    for (key, bytes) in tiles_res.fetcher.fetched() {
        if let Ok(img) = image::load_from_memory(&bytes) {
            let mut rgba = img.to_rgba8();
            tiles::grade_nocturnal_tile(rgba.as_mut());
            let (w, h) = rgba.dimensions();
            let im = Image::new(
                bevy::render::render_resource::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                bevy::render::render_resource::TextureDimension::D2,
                rgba.into_raw(),
                bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                bevy::asset::RenderAssetUsages::default(),
            );
            let h = images.add(im);
            tiles_res.images.insert(key, h);
        }
    }
    let water = if menu.location.is_some() { menu.pick.water_share(half_m, &tiles_res, &images, d.tile_px) } else { None };
    let missing = want.iter().filter(|k| !tiles_res.images.contains_key(k)).count();
    let pending = want.iter().filter(|k| !tiles_res.images.contains_key(k) && tiles_res.fetcher.asked.contains_key(k)).count();
    let info = if pending > 0 {
        "Scouting map tiles…".to_string()
    } else if missing > 0 {
        "Offline cartography · Click to place neighbourhood".to_string()
    } else {
        "Click to place neighbourhood  ·  Drag to pan".to_string()
    };
    for mut t in &mut lbls.coords {
        if t.0 != info {
            t.0 = info.clone();
        }
    }
    let ground_m_per_px = k * plat.to_radians().cos().max(0.05);
    let scale_m = nice_scale_m(ground_m_per_px * 96.0);
    let bar_w = Val::Px((scale_m / ground_m_per_px.max(1e-6)).clamp(24.0, 120.0).round() as f32);
    let scale_lbl = if scale_m >= 1000.0 { format!("{:.0} km", scale_m / 1000.0) } else { format!("{scale_m:.0} m") };
    for mut sb in &mut lbls.scale_bars {
        if sb.width != bar_w {
            sb.width = bar_w;
        }
    }
    for mut st in &mut lbls.scale_texts {
        if st.0 != scale_lbl {
            st.0 = scale_lbl.clone();
        }
    }
    let vis_side = (2.0 * half_m / k).max(14.0);
    let tag_lbl = if vis_side >= 150.0 {
        if let Some(loc) = &menu.location {
            let (head, _) = place_head_and_sub(&loc.label);
            format!("{head} · {side_m:.0} m")
        } else {
            format!("{side_m:.0} × {side_m:.0} m")
        }
    } else if vis_side >= 86.0 {
        format!("{side_m:.0} m")
    } else {
        String::new()
    };
    for mut bt in &mut lbls.box_tags {
        if bt.0 != tag_lbl {
            bt.0 = tag_lbl.clone();
        }
    }
    let left_top = [p.centre[0] - size[0] / 2.0 * k, p.centre[1] + size[1] / 2.0 * k];
    let mut have: Vec<Key> = vec![];
    for (e, Tile(key), mut n) in &mut placed {
        if !want.contains(key) {
            commands.entity(e).despawn();
            continue;
        }
        have.push(*key);
        let c = tiles::corner(*key);
        (n.left, n.top) = (Val::Px(((c[0] - left_top[0]) / k) as f32), Val::Px(((left_top[1] - c[1]) / k) as f32));
    }
    for key in want.iter().filter(|key| !have.contains(key)) {
        if let Some(h) = tiles_res.images.get(key) {
            let c = tiles::corner(*key);
            let n = Node {
                position_type: PositionType::Absolute,
                left: Val::Px(((c[0] - left_top[0]) / k) as f32),
                top: Val::Px(((left_top[1] - c[1]) / k) as f32),
                width: Val::Px(d.tile_px as f32),
                height: Val::Px(d.tile_px as f32),
                ..default()
            };
            let t = commands.spawn((n, ImageNode::new(h.clone()), Tile(*key), ZIndex(-1))).id();
            commands.entity(panel_e).add_child(t);
        }
    }
    let show_box = if menu.location.is_some() { Display::Flex } else { Display::None };
    for mut n in &mut boxes {
        if n.display != show_box {
            n.display = show_box;
        }
        let pin_x = (p.pin[0] - left_top[0]) / k;
        let pin_y = (left_top[1] - p.pin[1]) / k;
        n.left = Val::Px((pin_x - vis_side * 0.5) as f32);
        n.top = Val::Px((pin_y - vis_side * 0.5) as f32);
        (n.width, n.height) = (Val::Px(vis_side as f32), Val::Px(vis_side as f32));
    }
    menu.pick.water_share = water;
}

pub fn search(menu: &mut MenuState, address: String) {
    let found = menu.pick.found.clone();
    menu.status = format!("Searching {address}…");
    std::thread::spawn(move || {
        let r = sources::address::resolve(&address).map_err(|e| format!("{e:#}"));
        if let Ok(mut f) = found.lock() {
            *f = Some(r);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn superseded_search_cannot_replace_newer_results_or_a_manual_pin() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut pick = Pick::new(&super::super::def::load().unwrap());
        let old = pick.found.clone();
        pick.cancel_search();
        *pick.found.lock().unwrap() = Some(Err("current".into()));
        *old.lock().unwrap() = Some(Err("stale".into()));
        assert_eq!(pick.found.lock().unwrap().take().unwrap().unwrap_err(), "current");
        let previous = pick.found.clone();
        pick.cancel_search();
        *previous.lock().unwrap() = Some(Err("late".into()));
        assert!(pick.found.lock().unwrap().is_none());
    }

    #[test]
    fn picker_helpers_preserve_cursor_and_parse_coords() {
        assert_eq!(nice_scale_m(110.0), 100.0);
        assert_eq!(nice_scale_m(1200.0), 1000.0);
        let centre = [1000.0, 2000.0];
        let cursor = Vec2::new(120.0, -80.0);
        let old_k = 2.0;
        let new_k = 1.0;
        let world_before = [centre[0] + cursor.x as f64 * old_k, centre[1] - cursor.y as f64 * old_k];
        let new_centre = zoom_at(centre, cursor, old_k, new_k);
        let world_after = [new_centre[0] + cursor.x as f64 * new_k, new_centre[1] - cursor.y as f64 * new_k];
        assert!((world_before[0] - world_after[0]).abs() < 1e-6);
        assert!((world_before[1] - world_after[1]).abs() < 1e-6);
        assert_eq!(parse_latlon("35.17472, 128.56011"), Some((35.17472, 128.56011)));
        assert_eq!(parse_latlon("-33.8688 151.2093"), Some((-33.8688, 151.2093)));
        assert_eq!(parse_latlon("95.0, 10.0"), None);
        assert_eq!(parse_latlon("123 Main St"), None);
        let lim = tiles::world_m() * 0.5;
        let clamped = clamp_merc([lim * 2.0, -lim * 2.0]);
        assert!(clamped[0] < lim && clamped[1] > -lim);
        let g = grid_image(64, 64);
        assert_eq!(g.data.as_ref().map(Vec::len), Some(64 * 64 * 4));
    }
}
