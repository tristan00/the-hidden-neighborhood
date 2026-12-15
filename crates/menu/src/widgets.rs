//! The menu's widgets (VIS-160): buttons, choices (left and right cycle their options) and text
//! fields, each with a procedural icon; Tab and Shift+Tab (or the up and down arrows) move the
//! focus through them in order, Enter presses the focused one, a click focuses and presses. A press
//! is read by the screen as the widget's id (`Focus::pressed`).

use crate::def::MenuDef;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::text::FontSource;
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;

/// loaded OS sans-serif UI fonts for crisp Unicode rendering across world place names
#[derive(Resource, Clone, Default)]
pub struct MenuFonts {
    pub regular: Handle<Font>,
    pub bold: Handle<Font>,
}

impl MenuFonts {
    pub fn load(fonts: &mut Assets<Font>) -> MenuFonts {
        let pick = |paths: &[&str], assets: &mut Assets<Font>| -> Option<Handle<Font>> {
            paths.iter().find_map(|p| std::fs::read(p).ok().map(|b| assets.add(Font::from_bytes(b))))
        };
        let regular = pick(
            &[
                r"C:\Windows\Fonts\segoeui.ttf",
                r"C:\Windows\Fonts\arial.ttf",
                "/System/Library/Fonts/SFNS.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            ],
            fonts,
        )
        .unwrap_or_default();
        let bold = pick(
            &[
                r"C:\Windows\Fonts\segoeuib.ttf",
                r"C:\Windows\Fonts\segoeuisl.ttf",
                r"C:\Windows\Fonts\arialbd.ttf",
                "/System/Library/Fonts/SFNSBold.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            ],
            fonts,
        )
        .unwrap_or_else(|| regular.clone());
        MenuFonts { regular, bold }
    }

    pub fn font_regular(&self, px: f32) -> TextFont {
        TextFont { font: FontSource::Handle(self.regular.clone()), font_size: FontSize::Px(px), ..default() }
    }

    pub fn font_bold(&self, px: f32) -> TextFont {
        TextFont { font: FontSource::Handle(self.bold.clone()), font_size: FontSize::Px(px), ..default() }
    }
}

#[derive(Component, Clone)]
pub struct Widget {
    pub id: String,
    pub order: usize,
    pub primary: bool,
}

#[derive(Component)]
pub struct Choice {
    pub options: Vec<String>,
    pub at: usize,
}

#[derive(Component)]
pub struct Field {
    pub text: String,
}

/// the label text of a widget (a child)
#[derive(Component)]
pub struct Label;

/// a vertically scrollable menu panel
#[derive(Component)]
pub struct ScrollPanel;

#[derive(Resource, Default)]
pub struct Focus {
    pub at: usize,
    /// ids pressed this frame
    pub pressed: Vec<String>,
    /// choices changed this frame: id and the option now chosen
    pub chosen: Vec<(String, usize)>,
    /// fractional touchpad scroll accumulator for hovered choices
    pub scroll_acc: f32,
}

#[derive(Clone, Copy)]
pub enum Icon {
    Play,
    Pin,
    Build,
    Back,
    Load,
    Search,
    Quit,
    Pick,
}

/// pre-baked procedural icon textures created once at startup (avoids leaking GPU images on redraw)
#[derive(Clone)]
pub struct Icons([Handle<Image>; 8]);

impl Icons {
    pub fn new(d: &MenuDef, images: &mut Assets<Image>) -> Icons {
        let all = [Icon::Play, Icon::Pin, Icon::Build, Icon::Back, Icon::Load, Icon::Search, Icon::Quit, Icon::Pick];
        Icons(all.map(|i| {
            images.add(icon_image(d.icons.get(i.name()).map_or(&[][..], |v| v.as_slice()), d.icon_px as u32, d.icon_ink))
        }))
    }

    pub fn get(&self, i: Icon) -> Handle<Image> {
        self.0[i as usize].clone()
    }
}

fn rgb(c: [u8; 3]) -> Color {
    Color::srgb_u8(c[0], c[1], c[2])
}

/// unit-aware discrete scroll step (-1, 0, or +1) with fractional accumulation for precision touchpads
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

/// semantic color for menu status banners (coral for errors, accent blue for active actions)
pub fn status_color(msg: &str) -> Color {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("failed") || lower.contains("error") || lower.contains("not found") || lower.contains("cannot") {
        Color::srgb_u8(236, 104, 96)
    } else {
        Color::srgb_u8(136, 194, 248)
    }
}

pub fn text(d: &MenuDef, fonts: &MenuFonts, s: &str) -> impl Bundle {
    (Text::new(s), fonts.font_regular(d.font_size as f32), TextColor(rgb(d.text)))
}

pub fn muted_text(d: &MenuDef, fonts: &MenuFonts, s: &str) -> impl Bundle {
    (Text::new(s), fonts.font_regular((d.font_size * 0.85) as f32), TextColor(rgb(d.muted_text)))
}

pub fn section_heading(d: &MenuDef, fonts: &MenuFonts, s: &str) -> impl Bundle {
    (
        Text::new(s),
        fonts.font_bold((d.font_size * 0.76) as f32),
        TextColor(Color::srgb_u8(116, 184, 248)),
        Node { margin: UiRect::top(Val::Px(6.0)), ..default() },
    )
}

pub fn format_choice(name: &str, options: &[String], at: usize) -> String {
    let val = options.get(at).cloned().unwrap_or_default();
    if options.len() > 1 {
        format!("{name}: < {val} > ({}/{})", at + 1, options.len())
    } else {
        format!("{name}: {val}")
    }
}

impl Icon {
    pub fn name(self) -> &'static str {
        match self {
            Icon::Play => "play",
            Icon::Pin => "pin",
            Icon::Build => "build",
            Icon::Back => "back",
            Icon::Load => "load",
            Icon::Search => "search",
            Icon::Quit => "quit",
            Icon::Pick => "pick",
        }
    }
}

/// whether a point is inside a polygon (even-odd)
fn inside(poly: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut on = false;
    for (k, a) in poly.iter().enumerate() {
        let b = poly[(k + 1) % poly.len()];
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            on = !on;
        }
    }
    on
}

/// an icon drawn into an image: its polygons (defs/menu.toml [icons], in -1..1 with y up), the
/// ink set where any covers a texel's centre
pub fn icon_image(polys: &[Vec<[f32; 2]>], px: u32, ink: [u8; 3]) -> Image {
    let n = px as f32;
    let mut data = vec![0u8; (px * px * 4) as usize];
    for j in 0..px {
        for i in 0..px {
            let p = [((i as f32 + 0.5) / n) * 2.0 - 1.0, 1.0 - ((j as f32 + 0.5) / n) * 2.0];
            if polys.iter().any(|q| inside(q, p)) {
                let k = ((j * px + i) * 4) as usize;
                data[k..k + 4].copy_from_slice(&[ink[0], ink[1], ink[2], u8::MAX]);
            }
        }
    }
    Image::new(
        bevy::render::render_resource::Extent3d { width: px, height: px, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        data,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    )
}

fn face(d: &MenuDef) -> Node {
    let g = Val::Px(d.gap as f32);
    Node {
        padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
        column_gap: g,
        align_items: AlignItems::Center,
        border: UiRect::all(Val::Px(d.border_px as f32)),
        border_radius: BorderRadius::all(Val::Px(6.0)),
        ..default()
    }
}

/// a button with an icon and a label
#[allow(clippy::too_many_arguments)]
pub fn button(c: &mut ChildSpawnerCommands, d: &MenuDef, fonts: &MenuFonts, icons: &Icons, id: &str, label: &str, i: Icon, order: usize) {
    button_styled(c, d, fonts, icons, id, label, i, order, false);
}

/// a primary-accent action button
#[allow(clippy::too_many_arguments)]
pub fn primary_button(c: &mut ChildSpawnerCommands, d: &MenuDef, fonts: &MenuFonts, icons: &Icons, id: &str, label: &str, i: Icon, order: usize) {
    button_styled(c, d, fonts, icons, id, label, i, order, true);
}

#[allow(clippy::too_many_arguments)]
fn button_styled(c: &mut ChildSpawnerCommands, d: &MenuDef, fonts: &MenuFonts, icons: &Icons, id: &str, label: &str, i: Icon, order: usize, primary: bool) {
    let img = icons.get(i);
    let base = if primary { d.button_primary } else { d.button };
    c.spawn((face(d), BackgroundColor(rgb(base)), BorderColor::all(rgb(base)), Widget { id: id.into(), order, primary })).with_children(|b| {
        b.spawn((ImageNode::new(img), Node { width: Val::Px(d.icon_px as f32), height: Val::Px(d.icon_px as f32), ..default() }));
        if primary {
            b.spawn((Text::new(label), fonts.font_bold(d.font_size as f32), TextColor(rgb(d.text)), Label));
        } else {
            b.spawn((text(d, fonts, label), Label));
        }
    });
}

/// a choice among options, shown as "name: < option > (i/n)"
#[allow(clippy::too_many_arguments)]
pub fn choice(c: &mut ChildSpawnerCommands, d: &MenuDef, fonts: &MenuFonts, icons: &Icons, id: &str, name: &str, options: Vec<String>, at: usize, order: usize) {
    let img = icons.get(Icon::Pick);
    let shown = format_choice(name, &options, at);
    c.spawn((face(d), BackgroundColor(rgb(d.button)), BorderColor::all(rgb(d.button)), Widget { id: id.into(), order, primary: false }, Choice { options, at })).with_children(|b| {
        b.spawn((ImageNode::new(img), Node { width: Val::Px(d.icon_px as f32), height: Val::Px(d.icon_px as f32), ..default() }));
        b.spawn((text(d, fonts, &shown), Label, Name::new(name.to_string())));
    });
}

/// a text field
pub fn field(c: &mut ChildSpawnerCommands, d: &MenuDef, fonts: &MenuFonts, icons: &Icons, id: &str, start: &str, order: usize) {
    let img = icons.get(Icon::Search);
    c.spawn((face(d), BackgroundColor(rgb(d.button)), BorderColor::all(rgb(d.button)), Widget { id: id.into(), order, primary: false }, Field { text: start.into() })).with_children(|b| {
        b.spawn((ImageNode::new(img), Node { width: Val::Px(d.icon_px as f32), height: Val::Px(d.icon_px as f32), ..default() }));
        b.spawn((text(d, fonts, start), Label));
    });
}

/// tracks held arrow-key repeat so browsing long build/preset lists is effortless
#[derive(Default)]
pub struct KeyRepeat {
    key: Option<KeyCode>,
    timer: f64,
}

impl KeyRepeat {
    pub fn pulse(&mut self, keys: &ButtonInput<KeyCode>, candidates: &[KeyCode], dt: f64) -> Option<KeyCode> {
        for &k in candidates {
            if keys.just_pressed(k) {
                self.key = Some(k);
                self.timer = 0.32;
                return Some(k);
            }
        }
        if let Some(held) = self.key {
            if keys.pressed(held) {
                self.timer -= dt;
                if self.timer <= 0.0 {
                    self.timer = 0.075;
                    return Some(held);
                }
            } else {
                self.key = None;
            }
        }
        None
    }
}

/// keys and clicks move the focus, press buttons, cycle choices and type into fields
#[allow(clippy::too_many_arguments)]
pub fn input(
    d: Res<MenuDef>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time<Real>>,
    mut repeat: Local<KeyRepeat>,
    mut typed: MessageReader<KeyboardInput>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut focus: ResMut<Focus>,
    mut panels: Query<(&ComputedNode, &UiGlobalTransform, &mut ScrollPosition), With<ScrollPanel>>,
    mut widgets: Query<(&Widget, &ComputedNode, &UiGlobalTransform, &mut BorderColor, &mut BackgroundColor, Option<&mut Choice>, Option<&mut Field>, &Children), Without<ScrollPanel>>,
    mut labels: Query<(&mut Text, &mut TextColor, Option<&Name>), With<Label>>,
) {
    focus.pressed.clear();
    focus.chosen.clear();
    let mut order: Vec<usize> = widgets.iter().map(|w| w.0.order).collect();
    order.sort();
    if order.is_empty() {
        repeat.key = None;
        return;
    }
    let n = order.len();
    let mut at = order.iter().position(|o| *o == focus.at).unwrap_or(0);
    let prev_at = at;
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    let dt = time.delta_secs_f64().min(0.1);
    let rep = if !shift {
        repeat.pulse(&keys, &[KeyCode::ArrowDown, KeyCode::ArrowUp, KeyCode::ArrowRight, KeyCode::ArrowLeft], dt)
    } else {
        repeat.key = None;
        None
    };
    if rep == Some(KeyCode::ArrowDown) || (keys.just_pressed(KeyCode::Tab) && !shift) {
        at = (at + 1) % n;
    }
    if rep == Some(KeyCode::ArrowUp) || (keys.just_pressed(KeyCode::Tab) && shift) {
        at = (at + n - 1) % n;
    }
    let press_enter = keys.just_pressed(KeyCode::Enter);
    let press_space = keys.just_pressed(KeyCode::Space);
    let mut click_dir: i64 = 0;
    let step: i64 = if rep == Some(KeyCode::ArrowRight) {
        1
    } else if rep == Some(KeyCode::ArrowLeft) {
        -1
    } else {
        0
    };
    let cursor = windows.single().ok().and_then(|w| w.physical_cursor_position());
    let hovered = cursor.and_then(|p| widgets.iter().find(|w| w.1.contains_point(*w.2, p)).map(|w| w.0.order));
    let hovered_is_choice = hovered.is_some_and(|ord| widgets.iter().any(|w| w.0.order == ord && w.5.is_some()));
    // left-click focuses and activates buttons/choices (fields only focus, never auto-submit);
    // right-click on a choice cycles backward
    let left_click = buttons.just_pressed(MouseButton::Left);
    let right_click = buttons.just_pressed(MouseButton::Right);
    if left_click || right_click {
        if let Some(ord) = hovered {
            if let Some(pos) = order.iter().position(|o| *o == ord) {
                at = pos;
                click_dir = if right_click { -1 } else { 1 };
            }
        }
    }
    focus.at = order[at];
    let wheel_dir: i64 = if hovered_is_choice {
        -scroll_step(&mut focus.scroll_acc, &scroll)
    } else {
        focus.scroll_acc = 0.0;
        0
    };
    // scroll overflowing menu panels with the mouse wheel (when not cycling a choice) or keyboard focus
    let wheel_px = if !hovered_is_choice && scroll.delta.y != 0.0 {
        match scroll.unit {
            MouseScrollUnit::Line => -scroll.delta.y * 36.0,
            MouseScrollUnit::Pixel => -scroll.delta.y,
        }
    } else {
        0.0
    };
    let focused_bounds = if at != prev_at {
        widgets.iter().find(|w| w.0.order == focus.at).map(|w| {
            let half_h = w.1.size.y * 0.5;
            let cy = w.2.translation.y;
            (cy - half_h, cy + half_h)
        })
    } else {
        None
    };
    for (pnode, pat, mut sp) in &mut panels {
        let max_y = (pnode.content_size.y - pnode.size.y).max(0.0) * pnode.inverse_scale_factor();
        if wheel_px != 0.0 && cursor.is_some_and(|p| pnode.contains_point(*pat, p)) {
            sp.y = (sp.y + wheel_px).clamp(0.0, max_y);
        }
        if let Some((w_top, w_bot)) = focused_bounds {
            let p_top = pat.translation.y - pnode.size.y * 0.5;
            let p_bot = pat.translation.y + pnode.size.y * 0.5;
            let inv = pnode.inverse_scale_factor();
            if w_bot > p_bot {
                sp.y = (sp.y + (w_bot - p_bot) * inv + 12.0).clamp(0.0, max_y);
            } else if w_top < p_top {
                sp.y = (sp.y - (p_top - w_top) * inv - 12.0).clamp(0.0, max_y);
            }
        }
    }
    let mut text_in = String::new();
    let mut back_count: usize = 0;
    for k in typed.read().filter(|k| k.state == ButtonState::Pressed) {
        match &k.logical_key {
            Key::Backspace => back_count += 1,
            Key::Space => text_in.push(' '),
            Key::Character(c) => {
                for ch in c.chars().filter(|ch| !ch.is_control()) {
                    text_in.push(ch);
                }
            }
            _ => {}
        }
    }
    for (w, _, _, mut border, mut bg, choice, field, children) in &mut widgets {
        let focused = w.order == focus.at;
        let is_hover = hovered == Some(w.order);
        let fill = match (w.primary, focused, is_hover) {
            (true, true, _) => d.button_primary_focus,
            (true, false, true) => d.button_primary_hover,
            (true, false, false) => d.button_primary,
            (false, true, _) => d.button_focus,
            (false, false, true) => d.button_hover,
            (false, false, false) => d.button,
        };
        let rim = if focused {
            rgb(d.border_focus)
        } else if is_hover {
            Color::srgba_u8(d.border_focus[0], d.border_focus[1], d.border_focus[2], 140)
        } else {
            rgb(fill)
        };
        *border = BorderColor::all(rim);
        bg.0 = rgb(fill);
        let mut shown = None;
        if let Some(mut ch) = choice {
            let moved = if focused {
                if click_dir != 0 {
                    click_dir
                } else if press_enter || press_space {
                    1
                } else if step != 0 {
                    step
                } else if is_hover {
                    wheel_dir
                } else {
                    0
                }
            } else if is_hover {
                wheel_dir
            } else {
                0
            };
            if moved != 0 && ch.options.len() > 1 {
                let k = ch.options.len() as i64;
                ch.at = (ch.at as i64 + moved).rem_euclid(k) as usize;
                focus.chosen.push((w.id.clone(), ch.at));
                shown = Some((ch.options.clone(), ch.at));
            }
        } else if let Some(mut f) = field {
            if focused {
                let clear_field = (back_count > 0 && ctrl)
                    || keys.just_pressed(KeyCode::Delete)
                    || (ctrl && keys.just_pressed(KeyCode::KeyU));
                if clear_field {
                    f.text.clear();
                } else {
                    for _ in 0..back_count {
                        f.text.pop();
                    }
                    if !ctrl && !text_in.is_empty() {
                        f.text.push_str(&text_in);
                    }
                }
                if press_enter {
                    focus.pressed.push(w.id.clone());
                }
                let blink = ((time.elapsed_secs_f64() * 2.0) as u64).is_multiple_of(2);
                let (disp, col) = if f.text.is_empty() {
                    ("Type an address or lat, lon...".to_string(), Color::srgba_u8(d.text[0], d.text[1], d.text[2], 195))
                } else {
                    (if blink { format!("{}|", f.text) } else { format!("{} ", f.text) }, rgb(d.text))
                };
                for c in children.iter() {
                    if let Ok((mut t, mut tc, _)) = labels.get_mut(c) {
                        if t.0 != disp {
                            t.0 = disp.clone();
                        }
                        if tc.0 != col {
                            tc.0 = col;
                        }
                    }
                }
            } else {
                let (disp, col) = if f.text.is_empty() {
                    ("Address or lat, lon...".to_string(), rgb(d.muted_text))
                } else {
                    (f.text.clone(), rgb(d.text))
                };
                for c in children.iter() {
                    if let Ok((mut t, mut tc, _)) = labels.get_mut(c) {
                        if t.0 != disp {
                            t.0 = disp.clone();
                        }
                        if tc.0 != col {
                            tc.0 = col;
                        }
                    }
                }
            }
        } else if focused && (press_enter || press_space || click_dir > 0) {
            focus.pressed.push(w.id.clone());
        }
        if let Some((opts, idx)) = shown {
            for c in children.iter() {
                if let Ok((mut t, _, name)) = labels.get_mut(c) {
                    t.0 = match name {
                        Some(nm) => format_choice(nm.as_str(), &opts, idx),
                        None => opts.get(idx).cloned().unwrap_or_default(),
                    };
                }
            }
        }
    }
}
