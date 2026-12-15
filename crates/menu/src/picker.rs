//! The location picker (VIS-177, GAM316, SRC189): OpenStreetMap tiles under a square box of the
//! build's size and a pin at its centre. Drag the box to move it, drag elsewhere to pan, the wheel
//! zooms, Shift and the arrow keys move the box; an address searched by the geocoder (sources_core)
//! puts the box there, saying when the house number was not found; preset places (defs/places.toml)
//! too; build starts the build of the square (launch.rs).

use crate::def::MenuDef;
use crate::tiles::{self, Fetcher, Key};
use crate::widgets::{button, choice, field, muted_text, primary_button, section_heading, text, Field, Icon, Icons, MenuFonts, ScrollPanel, Widget};
use crate::{Menu, Root};
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// what the picker shows: the view's centre and the box's (Web Mercator m), the zoom, the size
pub struct Pick {
    pub centre: [f64; 2],
    pub pin: [f64; 2],
    pub z: u32,
    pub half: usize,
    pub presets: Vec<(String, f64, f64)>,
    pub preset: usize,
    pub found: Arc<Mutex<Option<Result<(f64, f64, String), String>>>>,
    pub asked: String,
    drag: Option<(bool, Vec2)>,
    last_click: Option<(f64, Vec2)>,
    scroll_acc: f32,
}

impl Pick {
    pub fn new(d: &MenuDef) -> Pick {
        let presets: Vec<(String, f64, f64)> = map::places::all().unwrap_or_default().into_iter().map(|p| (format!("{}, {}", p.name, p.city), p.lat, p.lon)).collect();
        let (lat, lon) = presets.first().map_or((0.0, 0.0), |p| (p.1, p.2));
        let (x, y) = map::proj::merc(lat, lon);
        Pick { centre: [x, y], pin: [x, y], z: d.zoom, half: d.halves.len() / 2, presets, preset: 0, found: Arc::default(), asked: String::new(), drag: None, last_click: None, scroll_acc: 0.0 }
    }
    pub fn latlon(&self) -> (f64, f64) {
        map::proj::from_merc(self.pin[0], self.pin[1])
    }
    fn go(&mut self, lat: f64, lon: f64) {
        let (x, y) = map::proj::merc(lat, lon);
        self.centre = [x, y];
        self.pin = [x, y];
    }
    /// Mercator metres per px at the zoom
    fn m_per_px(&self, d: &MenuDef) -> f64 {
        tiles::tile_m(self.z) / d.tile_px
    }
}

#[derive(Component)]
pub struct MapPanel;

#[derive(Component)]
pub struct BoxNode;

#[derive(Component)]
pub struct Tile(Key);

#[derive(Component)]
pub struct Said;

#[derive(Component)]
pub struct Coords;

#[derive(Component, Clone, Copy)]
pub enum MapBtn {
    ZoomIn,
    ZoomOut,
    Center,
}

/// parses direct `lat, lon` or `lat lon` coordinates typed into the address field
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

/// clamps a Web Mercator point inside the valid world square
pub fn clamp_merc(p: [f64; 2]) -> [f64; 2] {
    let lim = tiles::world_m() * 0.5 - 1.0;
    [p[0].clamp(-lim, lim), p[1].clamp(-lim, lim)]
}

/// new Mercator centre after zooming around `cursor` (logical px offset from panel centre)
pub fn zoom_at(centre: [f64; 2], cursor: Vec2, old_k: f64, new_k: f64) -> [f64; 2] {
    clamp_merc([centre[0] + cursor.x as f64 * (old_k - new_k), centre[1] - cursor.y as f64 * (old_k - new_k)])
}

#[derive(Resource)]
pub struct TileImages {
    pub fetcher: Fetcher,
    pub images: BTreeMap<Key, Handle<Image>>,
    pub shown: Vec<Key>,
}

pub fn spawn(commands: &mut Commands, d: &MenuDef, fonts: &MenuFonts, icons: &Icons, menu: &Menu) {
    let p = &menu.pick;
    let m = Val::Px(d.margin as f32);
    let border_col = Color::srgba_u8(d.panel_border[0], d.panel_border[1], d.panel_border[2], 120);
    let b = UiRect::all(Val::Px(1.0));
    commands.spawn((crate::screens::whole(), Root)).with_children(|r| {
        r.spawn(Node { width: Val::Percent(100.0), height: Val::Percent(100.0), flex_direction: FlexDirection::Row, column_gap: m, padding: UiRect::all(m), ..default() }).with_children(|row| {
            row.spawn((
                Node {
                    width: Val::Px(348.0),
                    max_height: Val::Percent(100.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(d.gap as f32),
                    padding: UiRect::axes(Val::Px(18.0), Val::Px(16.0)),
                    border: b,
                    border_radius: BorderRadius::all(Val::Px(10.0)),
                    align_self: AlignSelf::FlexStart,
                    flex_shrink: 0.0,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
                BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], d.panel[3].max(225))),
                BorderColor::all(border_col),
                ScrollPosition::default(),
                ScrollPanel,
            ))
            .with_children(|c| {
                let mut order = 0;
                let mut next = || {
                    order += 1;
                    order
                };
                c.spawn(section_heading(d, fonts, "LOCATION"));
                field(c, d, fonts, icons, "address", &p.asked, next());
                button(c, d, fonts, icons, "search", "Search address", Icon::Search, next());
                choice(c, d, fonts, icons, "preset", "Preset", p.presets.iter().map(|x| x.0.clone()).collect(), p.preset, next());
                choice(c, d, fonts, icons, "size", "Build size", d.halves.iter().map(|h| format!("{:.0} × {:.0} m", h * 2.0, h * 2.0)).collect(), p.half, next());
                primary_button(c, d, fonts, icons, "build", "Build this square", Icon::Build, next());
                button(c, d, fonts, icons, "back", "Back (Esc)", Icon::Back, next());
                c.spawn(muted_text(
                    d,
                    fonts,
                    "Drag pan · Drag box / right-click / dbl-click pin\nShift+arrows nudge · +/− zoom · Home center",
                ));
                c.spawn((
                    text(d, fonts, &menu.status),
                    Node { display: if menu.status.is_empty() { Display::None } else { Display::Flex }, ..default() },
                    Said,
                ));
            });
            row.spawn((
                Node {
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    min_width: Val::Px(320.0),
                    overflow: Overflow::clip(),
                    border: b,
                    border_radius: BorderRadius::all(Val::Px(10.0)),
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(d.button[0], d.button[1], d.button[2])),
                BorderColor::all(border_col),
                MapPanel,
            ))
            .with_children(|mp| {
                let b_col = d.box_colour;
                let col = Color::srgb_u8(b_col[0], b_col[1], b_col[2]);
                let fill = Color::srgba_u8(b_col[0], b_col[1], b_col[2], 32);
                let bar = Val::Px(d.border_px as f32);
                let pin = Val::Px(d.icon_px as f32);
                let halo = Color::srgba_u8(10, 12, 16, 220);
                let halo_w = Val::Px((d.border_px + 2.0) as f32);
                let halo_pin = Val::Px((d.icon_px + 2.0) as f32);
                mp.spawn((
                    Node { position_type: PositionType::Absolute, border: UiRect::all(bar), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
                    BackgroundColor(fill),
                    BorderColor::all(col),
                    BoxNode,
                ))
                .with_children(|bx| {
                    // dark halo behind the yellow crosshair so the center pin reads crisply over bright map tiles
                    bx.spawn((Node { position_type: PositionType::Absolute, width: halo_pin, height: halo_w, ..default() }, BackgroundColor(halo)));
                    bx.spawn((Node { position_type: PositionType::Absolute, width: halo_w, height: halo_pin, ..default() }, BackgroundColor(halo)));
                    bx.spawn((Node { position_type: PositionType::Absolute, width: pin, height: bar, ..default() }, BackgroundColor(col)));
                    bx.spawn((Node { position_type: PositionType::Absolute, width: bar, height: pin, ..default() }, BackgroundColor(col)));
                });
                // corner zoom / recenter toolbar for mouse-only navigation
                let pill_bg = Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 228);
                mp.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        right: Val::Px(10.0),
                        top: Val::Px(10.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(6.0),
                        ..default()
                    },
                    ZIndex(3),
                ))
                .with_children(|bar_c| {
                    for (btn, lbl) in [(MapBtn::ZoomIn, Some("+")), (MapBtn::ZoomOut, Some("−")), (MapBtn::Center, None)] {
                        bar_c
                            .spawn((
                                Node {
                                    width: Val::Px(32.0),
                                    height: Val::Px(32.0),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    border: b,
                                    border_radius: BorderRadius::all(Val::Px(6.0)),
                                    ..default()
                                },
                                BackgroundColor(pill_bg),
                                BorderColor::all(border_col),
                                btn,
                            ))
                            .with_children(|t| {
                                match lbl {
                                    Some(s) => {
                                        t.spawn((Text::new(s), fonts.font_bold(d.font_size as f32), TextColor(Color::srgb_u8(d.text[0], d.text[1], d.text[2]))));
                                    }
                                    None => {
                                        t.spawn((
                                            ImageNode::new(icons.get(Icon::Pin)),
                                            Node { width: Val::Px(d.icon_px as f32), height: Val::Px(d.icon_px as f32), ..default() },
                                        ));
                                    }
                                }
                            });
                    }
                });
                // bottom-left live coordinates & build square size pill
                mp.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(10.0),
                        bottom: Val::Px(10.0),
                        padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
                        border: b,
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        ..default()
                    },
                    BackgroundColor(pill_bg),
                    BorderColor::all(border_col),
                    ZIndex(3),
                ))
                .with_children(|cp| {
                    cp.spawn((Text::new(""), fonts.font_regular((d.font_size * 0.85) as f32), TextColor(Color::srgb_u8(d.text[0], d.text[1], d.text[2])), Coords));
                });
            });
        });
    });
}

/// cursor offset from the map panel's centre (logical px), even if dragged outside its bounds
fn panel_offset(win: &Window, node: &ComputedNode, at: &UiGlobalTransform) -> Option<Vec2> {
    let p = win.physical_cursor_position()?;
    at.try_inverse().map(|i| i.transform_point2(p) * node.inverse_scale_factor())
}

/// the cursor over the map panel: its offset from the panel's centre (logical px)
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
    focus: ResMut<'w, crate::widgets::Focus>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    buttons: Res<'w, ButtonInput<MouseButton>>,
    scroll: Res<'w, AccumulatedMouseScroll>,
}

/// dragging, the wheel, Shift and the arrows; corner map buttons; tiles and build box
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update(
    mut commands: Commands,
    d: Res<MenuDef>,
    mut inp: PickerInput,
    mut menu: ResMut<Menu>,
    mut tiles_res: ResMut<TileImages>,
    mut images: ResMut<Assets<Image>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    panel: Query<(Entity, &ComputedNode, &UiGlobalTransform), With<MapPanel>>,
    mut map_btns: Query<(&MapBtn, &ComputedNode, &UiGlobalTransform, &mut BackgroundColor), Without<MapPanel>>,
    all_widgets: Query<(&Widget, Option<&Field>)>,
    mut boxes: Query<&mut Node, (With<BoxNode>, Without<Tile>, Without<Said>)>,
    mut placed: Query<(Entity, &Tile, &mut Node), (Without<BoxNode>, Without<Said>)>,
    mut said: Query<(&mut Node, &mut Text, &mut TextColor), (With<Said>, Without<Coords>, Without<BoxNode>, Without<Tile>)>,
    mut coords: Query<&mut Text, (With<Coords>, Without<Said>)>,
) {
    let (time, focus, keys, buttons, scroll) = (&inp.time, &mut inp.focus, &inp.keys, &inp.buttons, &inp.scroll);
    let Ok((panel_e, node, at)) = panel.single() else { return };
    let win = windows.single().ok();
    let menu = &mut *menu;
    let p = &mut menu.pick;
    let mut field_focused = false;
    let mut build_order = None;
    for (w, f) in &all_widgets {
        if w.id == "build" {
            build_order = Some(w.order);
        }
        if w.id == "address" {
            field_focused = w.order == focus.at;
            if let Some(f) = f {
                if p.asked != f.text {
                    p.asked = f.text.clone();
                }
            }
        }
    }
    let mut k = p.m_per_px(&d);
    let (lat, _) = p.latlon();
    // the box's half side in Mercator m: ground metres stretched by 1 / cos(latitude)
    let half_m = d.halves.get(p.half).copied().unwrap_or_default() / lat.to_radians().cos().max(0.05);
    let cursor = win.and_then(|w| over_panel(w, node, at));
    let phys_cursor = win.and_then(|w| w.physical_cursor_position());
    let now = time.elapsed_secs_f64();
    let mut btn_clicked = false;
    for (&btn, bn, bat, mut bg) in &mut map_btns {
        let hovered = phys_cursor.is_some_and(|pt| bn.contains_point(*bat, pt));
        let want_bg = if hovered {
            Color::srgba_u8(d.button_hover[0], d.button_hover[1], d.button_hover[2], 240)
        } else {
            Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 228)
        };
        if bg.0 != want_bg {
            bg.0 = want_bg;
        }
        if hovered && buttons.just_pressed(MouseButton::Left) {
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
        if buttons.just_pressed(MouseButton::Left) || buttons.just_pressed(MouseButton::Right) {
            // interacting with the map panel blurs the address box so +/-/Home/C map shortcuts work immediately
            if field_focused {
                if let Some(ord) = build_order {
                    focus.at = ord;
                    field_focused = false;
                }
            }
        }
        if buttons.just_pressed(MouseButton::Left) {
            let is_double = p.last_click.is_some_and(|(t, pos)| now - t <= 0.32 && (c - pos).length() <= 8.0);
            if is_double {
                p.last_click = None;
                p.pin = m;
                let z = (p.z + 1).min(d.zoom_range[1]);
                p.z = z;
                p.centre = m;
                k = p.m_per_px(&d);
                p.drag = None;
            } else {
                p.last_click = Some((now, c));
                // keep the build marker grabbable even when zoomed out to region/continent scale
                let hit_half = half_m.max(8.0 * k);
                let on_box = (m[0] - p.pin[0]).abs() <= hit_half && (m[1] - p.pin[1]).abs() <= hit_half;
                p.drag = Some((on_box, c));
            }
        }
        if buttons.just_pressed(MouseButton::Right) {
            p.pin = m;
        }
        let wheel = crate::widgets::scroll_step(&mut p.scroll_acc, scroll);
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
    if !field_focused {
        let zoom_step: i64 = if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd) {
            1
        } else if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract) {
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
        if keys.just_pressed(KeyCode::Home) || keys.just_pressed(KeyCode::KeyC) {
            p.centre = p.pin;
        }
    }
    if let (Some((on_box, last)), Some(c)) = (p.drag, win.and_then(|w| panel_offset(w, node, at))) {
        let dm = [(c.x - last.x) as f64 * k, -(c.y - last.y) as f64 * k];
        if on_box {
            p.pin = clamp_merc([p.pin[0] + dm[0], p.pin[1] + dm[1]]);
        } else {
            p.centre = clamp_merc([p.centre[0] - dm[0], p.centre[1] - dm[1]]);
        }
        p.drag = Some((on_box, c));
    }
    if !buttons.pressed(MouseButton::Left) {
        p.drag = None;
    }
    let size = [node.size.x as f64 * node.inverse_scale_factor() as f64, node.size.y as f64 * node.inverse_scale_factor() as f64];
    if keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight) {
        let step = 2.0 * half_m * d.box_step;
        let mut nudged = false;
        for (key, dx, dy) in [(KeyCode::ArrowLeft, -step, 0.0), (KeyCode::ArrowRight, step, 0.0), (KeyCode::ArrowUp, 0.0, step), (KeyCode::ArrowDown, 0.0, -step)] {
            if keys.just_pressed(key) {
                p.pin = clamp_merc([p.pin[0] + dx, p.pin[1] + dy]);
                nudged = true;
            }
        }
        // keep a nudged build square from wandering off-screen
        if nudged {
            let lim_x = (size[0] * 0.4 * k).max(half_m);
            let lim_y = (size[1] * 0.4 * k).max(half_m);
            p.centre = clamp_merc([
                p.centre[0].clamp(p.pin[0] - lim_x, p.pin[0] + lim_x),
                p.centre[1].clamp(p.pin[1] - lim_y, p.pin[1] + lim_y),
            ]);
        }
    }
    // a search's answer
    let answer = p.found.lock().ok().and_then(|mut f| f.take());
    if let Some(a) = answer {
        menu.status = match a {
            Ok((lat, lon, label)) => {
                p.go(lat, lon);
                match crate::launch::house_miss(&p.asked, &label) {
                    Some(n) => format!("{label}\n(house number {n} not found: the box is on the street or the area)"),
                    None => label,
                }
            }
            Err(e) => format!("Not found: {e}"),
        };
    }
    let said_disp = if menu.status.is_empty() { Display::None } else { Display::Flex };
    let said_col = crate::widgets::status_color(&menu.status);
    for (mut n, mut t, mut tc) in &mut said {
        if n.display != said_disp {
            n.display = said_disp;
        }
        if t.0 != menu.status {
            t.0 = menu.status.clone();
        }
        if tc.0 != said_col {
            tc.0 = said_col;
        }
    }
    let (plat, plon) = p.latlon();
    let side_m = d.halves.get(p.half).copied().unwrap_or_default() * 2.0;
    let p = &menu.pick;
    let want = tiles::cover(p.centre, size, p.z, d.tile_px);
    if want != tiles_res.shown {
        tiles_res.fetcher.want(&want);
        tiles_res.shown = want.clone();
    }
    for (key, bytes) in tiles_res.fetcher.fetched() {
        if let Ok(img) = image::load_from_memory(&bytes) {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let im = Image::new(
                bevy::render::render_resource::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                bevy::render::render_resource::TextureDimension::D2,
                rgba.into_raw(),
                bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                bevy::asset::RenderAssetUsages::default(),
            );
            let h = images.add(im);
            tiles_res.images.insert(key, h.clone());
        }
    }
    let missing = want.iter().filter(|k| !tiles_res.images.contains_key(k)).count();
    let pending = want.iter().filter(|k| !tiles_res.images.contains_key(k) && tiles_res.fetcher.asked.contains_key(k)).count();
    let tile_state = if pending > 0 {
        "  ·  loading tiles…"
    } else if missing > 0 {
        "  ·  tiles unavailable"
    } else {
        ""
    };
    let info = format!("{plat:.5}, {plon:.5}  ·  {side_m:.0} × {side_m:.0} m  ·  zoom {}{tile_state}", p.z);
    for mut t in &mut coords {
        if t.0 != info {
            t.0 = info.clone();
        }
    }
    // tiles: one node per wanted tile with an image, placed from the view's top-left corner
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
            let n = Node { position_type: PositionType::Absolute, left: Val::Px(((c[0] - left_top[0]) / k) as f32), top: Val::Px(((left_top[1] - c[1]) / k) as f32), width: Val::Px(d.tile_px as f32), height: Val::Px(d.tile_px as f32), ..default() };
            let t = commands.spawn((n, ImageNode::new(h.clone()), Tile(*key), ZIndex(-1))).id();
            commands.entity(panel_e).add_child(t);
        }
    }
    for mut n in &mut boxes {
        let vis_side = (2.0 * half_m / k).max(14.0);
        let pin_x = (p.pin[0] - left_top[0]) / k;
        let pin_y = (left_top[1] - p.pin[1]) / k;
        n.left = Val::Px((pin_x - vis_side * 0.5) as f32);
        n.top = Val::Px((pin_y - vis_side * 0.5) as f32);
        (n.width, n.height) = (Val::Px(vis_side as f32), Val::Px(vis_side as f32));
    }
}

/// search an address in the background (or jump directly offline when given `lat, lon` coordinates)
pub fn search(menu: &mut Menu, address: String) {
    menu.pick.asked = address.clone();
    if let Some((lat, lon)) = parse_latlon(&address) {
        menu.pick.go(lat, lon);
        menu.status = format!("Moved to {lat:.5}, {lon:.5}");
        return;
    }
    let found = menu.pick.found.clone();
    menu.status = format!("Searching {address}…");
    std::thread::spawn(move || {
        let r = sources_core::geocode::geocode(&address).map_err(|e| format!("{e:#}"));
        if let Ok(mut f) = found.lock() {
            *f = Some(r);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_def_loads_and_zoom_at_preserves_cursor_world_point() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let d = crate::def::load().expect("menu.toml loads");
        assert!(d.border_focus != d.button_focus);
        assert!(d.button_primary != d.button);
        assert_eq!(crate::widgets::format_choice("place", &["a".into(), "b".into()], 1), "place: < b > (2/2)");
        assert_eq!(crate::widgets::format_choice("place", &["only".into()], 0), "place: only");
        let centre = [1000.0, 2000.0];
        let cursor = Vec2::new(120.0, -80.0);
        let old_k = 2.0;
        let new_k = 1.0;
        let world_before = [centre[0] + cursor.x as f64 * old_k, centre[1] - cursor.y as f64 * old_k];
        let new_centre = zoom_at(centre, cursor, old_k, new_k);
        let world_after = [new_centre[0] + cursor.x as f64 * new_k, new_centre[1] - cursor.y as f64 * new_k];
        assert!((world_before[0] - world_after[0]).abs() < 1e-6);
        assert!((world_before[1] - world_after[1]).abs() < 1e-6);
        // verify lightweight prefix metadata extraction handles nested objects and escaped quotes
        let sample = r#"{"meta":{"lat":51.99,"lon":5.90,"half_size":250.0,"label":"Gelderland \"Park\"","curb_height":0.12,"generated_by":"test","attribution":[],"known":{"buildings":["osm"]}},"streets":[]}"#;
        let meta = crate::launch::parse_meta_prefix(sample).expect("meta prefix parses");
        assert_eq!(meta.label, "Gelderland \"Park\"");
        assert_eq!(meta.half_size, 250.0);
        let b = crate::launch::Build { name: "nl_0028".into(), label: "Gelderland".into(), half_size: 250.0, dir: std::path::PathBuf::new() };
        assert_eq!(b.display_name(), "nl_0028 — Gelderland");
        let b2 = crate::launch::Build { name: "no_0006".into(), label: "no_0006 (industrial), Oslo, Norway".into(), half_size: 250.0, dir: std::path::PathBuf::new() };
        assert_eq!(b2.display_name(), "no_0006 — Oslo, Norway");
        assert_eq!(crate::launch::title_case("red_fox"), "Red fox");
        // precision touchpad pixel scroll accumulates across small frames instead of dropping events
        let mut acc = 0.0f32;
        let small = AccumulatedMouseScroll { unit: bevy::input::mouse::MouseScrollUnit::Pixel, delta: Vec2::new(0.0, 8.0) };
        assert_eq!(crate::widgets::scroll_step(&mut acc, &small), 0);
        assert_eq!(crate::widgets::scroll_step(&mut acc, &small), 1);
        // direct coordinate parsing works offline for comma- and space-separated lat/lon pairs
        assert_eq!(parse_latlon("35.17472, 128.56011"), Some((35.17472, 128.56011)));
        assert_eq!(parse_latlon("-33.8688 151.2093"), Some((-33.8688, 151.2093)));
        assert_eq!(parse_latlon("95.0, 10.0"), None);
        assert_eq!(parse_latlon("123 Main St"), None);
        // Web Mercator clamping keeps dragged coordinates inside valid world bounds
        let lim = tiles::world_m() * 0.5;
        let clamped = clamp_merc([lim * 2.0, -lim * 2.0]);
        assert!(clamped[0] < lim && clamped[1] > -lim);
        // shared semantic status color distinguishes errors from active progress across all menu screens
        assert_ne!(crate::widgets::status_color("Not found: xyz"), crate::widgets::status_color("Launching fr_0014…"));
    }
}
