//! The window's interface (defs/render/ui.toml): the redesigned corner HUD and debug overlay,
//! minimap and whole-map explorer, third-person cutaway, screenshots/marks/video, and structured
//! modals for settings (F10) and controls reference (F1). Offline frames draw none of it.

pub mod cutaway;
pub mod hud;
pub mod marks;
pub mod minimap;
pub mod settings;
pub mod video;

use crate::defs::Defs;
use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::text::FontSource;
use bevy::ui::UiGlobalTransform;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct UiDef {
    pub font_size: f64,
    pub margin: f64,
    pub panel: [u8; 3],
    pub panel_alpha: f64,
    pub text: [u8; 3],
    pub border_px: f64,
    pub border: [u8; 3],
    pub sensitivity: [f64; 3],
    pub fov: [f64; 3],
    pub ui_scale: [f64; 3],
    pub volume: [f64; 3],
    pub settings_visible: usize,
    pub minimap_texels: u32,
    pub minimap_px: f64,
    pub minimap_span: f64,
    pub arrow_px: f64,
    pub cutaway_radius: f64,
    pub marks_file: String,
    pub notice_s: f64,
}

/// logical viewport size when rendering UI headlessly without an OS window
#[derive(Resource, Clone, Copy, Debug)]
pub struct ViewportSize(pub Vec2);

/// marker on interactive/opaque HUD panels so 3D ground click-to-move ignores clicks over HUD chrome
#[derive(Component)]
pub struct HudBlock;

/// capitalizes the first Unicode character and turns underscores into spaces
pub fn title_case(raw: &str) -> String {
    let clean = raw.trim().replace('_', " ");
    let mut chars = clean.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// capitalizes parenthesized species names like `"(red fox)"` -> `"(Red fox)"` in a phrase
pub fn format_species_parens(raw: &str) -> String {
    let trimmed = raw.trim();
    if let (Some(open), Some(close)) = (trimmed.find('('), trimmed.find(')')) {
        if close > open + 1 {
            let inside = title_case(&trimmed[open + 1..close]);
            return format!("{}({}){}", &trimmed[..open], inside, &trimmed[close + 1..]);
        }
    }
    trimmed.to_string()
}

/// formats a year and 1-based day-of-year cleanly as `"Jun 21"`
pub fn format_date(year: i64, day: u32) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut m = 0usize;
    let mut d = day.max(1);
    let days = map::calendar::month_days(year);
    while m + 1 < days.len() && d > days[m] {
        d -= days[m];
        m += 1;
    }
    format!("{} {}", MONTHS[m.min(11)], d)
}

/// loaded UI font faces (clean OS sans-serif with full Unicode coverage, falling back to Bevy default)
#[derive(Resource, Clone, Default)]
pub struct UiFonts {
    pub regular: Handle<Font>,
    pub bold: Handle<Font>,
}

impl UiFonts {
    pub fn font_regular(&self, px: f32) -> TextFont {
        TextFont { font: FontSource::Handle(self.regular.clone()), font_size: FontSize::Px(px), ..default() }
    }

    pub fn font_bold(&self, px: f32) -> TextFont {
        TextFont { font: FontSource::Handle(self.bold.clone()), font_size: FontSize::Px(px), ..default() }
    }
}

fn load_first_font(fonts: &mut Assets<Font>, candidates: &[&str]) -> Option<Handle<Font>> {
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            return Some(fonts.add(Font::from_bytes(bytes)));
        }
    }
    None
}

/// loads OS sans-serif regular and bold fonts once so Unicode glyphs (·, °, —, ß, accented street names) render crisply
pub fn init_fonts(app: &mut App) {
    let regular_paths: &[&str] = &[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];
    let bold_paths: &[&str] = &[
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\segoeuisl.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        "/System/Library/Fonts/SFNSBold.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
    ];
    let ui_fonts = if let Some(mut assets) = app.world_mut().get_resource_mut::<Assets<Font>>() {
        let reg = load_first_font(&mut assets, regular_paths).unwrap_or_default();
        let bold = load_first_font(&mut assets, bold_paths).unwrap_or_else(|| reg.clone());
        UiFonts { regular: reg, bold }
    } else {
        UiFonts::default()
    };
    app.insert_resource(ui_fonts);
}

/// canonical global UI stacking layers so modals and the big map always sit cleanly above corner HUD
pub const Z_HUD: i32 = 0;
pub const Z_FLASH: i32 = 10;
pub const Z_BIG_MAP_SCRIM: i32 = 18;
pub const Z_BIG_MAP: i32 = 20;
pub const Z_PLAY_MODAL: i32 = 30;
pub const Z_MODAL: i32 = 40;

/// unified visual tokens for rounded glass panels, keycaps, dividers, and semantic text accents
pub const RADIUS_CARD: f32 = 8.0;
pub const RADIUS_PILL: f32 = 4.0;
pub const COL_MUTED: Color = Color::srgb_u8(152, 166, 188);
pub const COL_ACCENT: Color = Color::srgb_u8(116, 184, 248);
pub const COL_OK: Color = Color::srgb_u8(102, 208, 138);
pub const COL_WARN: Color = Color::srgb_u8(242, 186, 82);
pub const COL_DANGER: Color = Color::srgb_u8(236, 92, 86);
pub const COL_KEYCAP_BG: Color = Color::srgba_u8(38, 48, 64, 235);
pub const COL_KEYCAP_BORDER: Color = Color::srgba_u8(120, 142, 174, 150);
pub const COL_DIVIDER: Color = Color::srgba_u8(140, 160, 188, 56);
pub const COL_ROW_SELECTED: Color = Color::srgba_u8(56, 98, 148, 190);
pub const COL_ROW_HOVER: Color = Color::srgba_u8(40, 52, 72, 130);

/// shared kingdom color palette used consistently on the expanded map and the Living Kingdoms sidebar
pub const KINGDOM_PALETTE: [[u8; 3]; 8] = [
    [110, 214, 134],
    [238, 178, 86],
    [120, 192, 244],
    [226, 118, 212],
    [238, 116, 102],
    [178, 224, 96],
    [144, 152, 242],
    [240, 216, 128],
];

pub fn kingdom_color(k: usize) -> Color {
    let c = KINGDOM_PALETTE[k % KINGDOM_PALETTE.len()];
    Color::srgb_u8(c[0], c[1], c[2])
}

pub fn set_disp(nodes: &mut Query<&mut Node>, e: Entity, d: Display) {
    if let Ok(mut n) = nodes.get_mut(e) {
        if n.display != d {
            n.display = d;
        }
    }
}

pub fn set_text(texts: &mut Query<&mut Text>, e: Entity, val: &str) {
    if let Ok(mut t) = texts.get_mut(e) {
        if t.0 != val {
            t.0 = val.to_string();
        }
    }
}

pub fn set_tc(colors: &mut Query<&mut TextColor>, e: Entity, c: Color) {
    if let Ok(mut tc) = colors.get_mut(e) {
        if tc.0 != c {
            tc.0 = c;
        }
    }
}

pub fn set_bg(bgs: &mut Query<&mut BackgroundColor>, e: Entity, c: Color) {
    if let Ok(mut bg) = bgs.get_mut(e) {
        if bg.0 != c {
            bg.0 = c;
        }
    }
}

pub fn set_bc(borders: &mut Query<&mut BorderColor>, e: Entity, c: Color) {
    let bc = BorderColor::all(c);
    if let Ok(mut br) = borders.get_mut(e) {
        if *br != bc {
            *br = bc;
        }
    }
}

/// spawns a compact rounded keycap badge and returns `(pill_entity, text_entity)`
pub fn spawn_keycap(
    parent: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    fs: f32,
    label: &str,
    fg: Color,
) -> (Entity, Entity) {
    let mut text_e = Entity::PLACEHOLDER;
    let pill_e = parent
        .spawn((
            Node {
                min_width: Val::Px(24.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                padding: UiRect::axes(Val::Px(6.0), Val::Px(1.5)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(COL_KEYCAP_BG),
            BorderColor::all(COL_KEYCAP_BORDER),
        ))
        .with_children(|cap| {
            text_e = cap.spawn((Text::new(label), fonts.font_bold(fs), TextColor(fg))).id();
        })
        .id();
    (pill_e, text_e)
}

/// spawns a compact clickable `×` close button for modal and overlay headers
pub fn spawn_close_btn<M: Component>(parent: &mut ChildSpawnerCommands, fonts: &UiFonts, fs: f32, marker: M) {
    parent
        .spawn((
            Node {
                width: Val::Px(26.0),
                height: Val::Px(26.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(RADIUS_PILL)),
                ..default()
            },
            BackgroundColor(COL_KEYCAP_BG),
            BorderColor::all(COL_KEYCAP_BORDER),
            marker,
        ))
        .with_children(|btn| {
            btn.spawn((Text::new("×"), fonts.font_bold(fs + 1.0), TextColor(COL_MUTED)));
        });
}

/// scrolls a vertically scrollable UI container when the mouse wheel moves while hovering it
pub fn scroll_node(
    cursor: Option<Vec2>,
    scroll: &AccumulatedMouseScroll,
    node: &ComputedNode,
    at: &UiGlobalTransform,
    sp: &mut ScrollPosition,
) {
    if scroll.delta.y == 0.0 || !settings::node_hovered(cursor, node, at) {
        return;
    }
    let dy = match scroll.unit {
        MouseScrollUnit::Line => -scroll.delta.y * 36.0,
        MouseScrollUnit::Pixel => -scroll.delta.y,
    };
    let max_y = (node.content_size.y - node.size.y).max(0.0) * node.inverse_scale_factor();
    sp.y = (sp.y + dy).clamp(0.0, max_y);
}

pub fn card_border(d: &UiDef) -> BorderColor {
    BorderColor::all(Color::srgba_u8(d.border[0], d.border[1], d.border[2], 96))
}

pub fn panel_bg(d: &UiDef) -> BackgroundColor {
    BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], (d.panel_alpha * u8::MAX as f64) as u8))
}

pub fn modal_bg(d: &UiDef) -> BackgroundColor {
    BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 238))
}

pub fn scrim_bg() -> BackgroundColor {
    BackgroundColor(Color::srgba_u8(6, 9, 14, 175))
}

pub fn text_color(d: &UiDef) -> Color {
    Color::srgb_u8(d.text[0], d.text[1], d.text[2])
}

/// true whenever a blocking modal screen (settings or controls help) is open or just dismissed
pub fn modal_open(settings: &settings::Settings, help: Option<&hud::Help>) -> bool {
    settings.open || settings.closed_frame || help.is_some_and(|h| h.0)
}

/// true whenever corner HUD widgets should hide (HUD toggled off, big map open, or any modal/pause/death screen active)
pub fn hud_suppressed(
    hud_visible: Option<&hud::HudVisible>,
    settings: &settings::Settings,
    help: Option<&hud::Help>,
    plan: Option<&minimap::Plan>,
    play: Option<&crate::play::Play>,
) -> bool {
    hud_visible.is_some_and(|h| !h.0)
        || modal_open(settings, help)
        || plan.is_some_and(|p| p.big)
        || play.is_some_and(|p| p.blocking_overlay())
}

/// the interface's scale follows the settings
fn scale(settings: Res<settings::Settings>, mut ui: ResMut<UiScale>) {
    if settings.is_changed() {
        ui.0 = settings.ui_scale as f32;
    }
}

pub fn plugin(app: &mut App) {
    app.add_plugins(FrameTimeDiagnosticsPlugin::default())
        .init_resource::<hud::Notice>()
        .init_resource::<video::Recording>()
        .init_resource::<hud::Debug>()
        .init_resource::<hud::Help>()
        .init_resource::<hud::HudVisible>()
        .init_resource::<cutaway::Cutaway>()
        .add_systems(Startup, (hud::spawn, minimap::spawn))
        .add_systems(Update, (settings::keys, hud::toggle_help, hud::hint_clicks).chain().before(crate::camera::controls::steer))
        .add_systems(
            Update,
            (
                hud::toggle_debug,
                hud::toggle_hud,
                marks::keys,
                video::keys,
                minimap::settle,
                cutaway::follow,
                scale,
            )
                .after(hud::hint_clicks),
        )
        // run minimap and HUD updates after camera::controls::place (and play::step) so mode,
        // bearing, coordinates, and follow state never lag by one frame
        .add_systems(Update, (minimap::follow, hud::update).after(crate::camera::controls::place));
}

/// the settings, or the defaults with the reason the file was not read
pub fn load_settings(d: &Defs) -> anyhow::Result<settings::Settings> {
    match settings::Settings::load(d) {
        Ok(s) => Ok(s),
        Err(e) => {
            eprintln!("{e:#}; using the default settings");
            settings::Settings::defaults(d)
        }
    }
}
