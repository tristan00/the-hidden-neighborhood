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
use std::collections::BTreeMap;
use std::path::Path;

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

#[derive(Resource, Clone, Copy, Debug)]
pub struct ViewportSize(pub Vec2);

#[derive(Component)]
pub struct HudBlock;

pub fn title_case(raw: &str) -> String {
    let clean = raw.trim().replace('_', " ");
    let mut chars = clean.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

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

#[derive(Resource, Clone, Default)]
pub struct UiFonts {
    pub regular: Handle<Font>,
    pub bold: Handle<Font>,
    pub mono: Handle<Font>,
    pub icons: BTreeMap<String, Handle<Image>>,
}

impl UiFonts {
    pub fn font_regular(&self, px: f32) -> TextFont {
        TextFont { font: FontSource::Handle(self.regular.clone()), font_size: FontSize::Px(px), ..default() }
    }

    pub fn font_bold(&self, px: f32) -> TextFont {
        TextFont { font: FontSource::Handle(self.bold.clone()), font_size: FontSize::Px(px), ..default() }
    }

    pub fn font_mono(&self, px: f32) -> TextFont {
        TextFont { font: FontSource::Handle(self.mono.clone()), font_size: FontSize::Px(px), ..default() }
    }

    pub fn icon(&self, name: &str) -> Option<Handle<Image>> {
        self.icons.get(name).cloned()
    }
}

fn load_font_file(fonts: &mut Assets<Font>, path: &Path) -> Option<Handle<Font>> {
    let bytes = std::fs::read(path).ok()?;
    Some(fonts.add(Font::from_bytes(bytes)))
}

pub fn load_png_image(path: &Path) -> Option<Image> {
    let bytes = std::fs::read(path).ok()?;
    let dyn_img = image::load_from_memory(&bytes).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some(Image::new(
        bevy::render::render_resource::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        rgba.into_raw(),
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    ))
}

fn load_ui_icons(root: &Path, images: &mut Assets<Image>) -> BTreeMap<String, Handle<Image>> {
    let mut out = BTreeMap::new();
    let dir = root.join("assets/ui/icons");
    let Ok(entries) = std::fs::read_dir(&dir) else { return out };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        if let Some(img) = load_png_image(&path) {
            out.insert(stem.to_string(), images.add(img));
        }
    }
    out
}

pub fn init_fonts(app: &mut App) {
    let root = map::defs::root();
    let fonts_dir = root.join("assets/fonts");
    let icons = if let Some(mut imgs) = app.world_mut().get_resource_mut::<Assets<Image>>() {
        load_ui_icons(root, &mut imgs)
    } else {
        BTreeMap::new()
    };
    let ui_fonts = if let Some(mut assets) = app.world_mut().get_resource_mut::<Assets<Font>>() {
        let regular = load_font_file(&mut assets, &fonts_dir.join("ui_sans.ttf")).unwrap_or_default();
        let bold = load_font_file(&mut assets, &fonts_dir.join("ui_bold.ttf")).unwrap_or_else(|| regular.clone());
        let mono = load_font_file(&mut assets, &fonts_dir.join("mono.ttf")).unwrap_or_else(|| regular.clone());
        UiFonts { regular, bold, mono, icons }
    } else {
        UiFonts { icons, ..default() }
    };
    app.insert_resource(ui_fonts);
}

pub const Z_HUD: i32 = 0;
pub const Z_FLASH: i32 = 10;
pub const Z_BIG_MAP_SCRIM: i32 = 18;
pub const Z_BIG_MAP: i32 = 20;
pub const Z_PLAY_MODAL: i32 = 30;
pub const Z_MODAL: i32 = 40;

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

pub fn spawn_icon(parent: &mut ChildSpawnerCommands, fonts: &UiFonts, name: &str, px: f32, tint: Color) -> Option<Entity> {
    let img = fonts.icon(name)?;
    Some(
        parent
            .spawn((
                ImageNode::new(img).with_color(tint),
                Node { width: Val::Px(px), height: Val::Px(px), flex_shrink: 0.0, ..default() },
            ))
            .id(),
    )
}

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
            if spawn_icon(btn, fonts, "close", 14.0, COL_MUTED).is_none() {
                btn.spawn((Text::new("×"), fonts.font_bold(fs + 1.0), TextColor(COL_MUTED)));
            }
        });
}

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

pub fn vignette_image(size: u32) -> Image {
    let n = size.max(16);
    let nf = n as f32;
    let mut data = vec![0u8; (n * n * 4) as usize];
    for j in 0..n {
        let v = ((j as f32 + 0.5) / nf) * 2.0 - 1.0;
        for i in 0..n {
            let u = ((i as f32 + 0.5) / nf) * 2.0 - 1.0;
            let r = (u * u + v * v).sqrt();
            let edge = ((r - 0.52) / 0.88).clamp(0.0, 1.0);
            let a = (edge * edge * (3.0 - 2.0 * edge) * 255.0).round().clamp(0.0, 255.0) as u8;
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

pub fn card_border(d: &UiDef) -> BorderColor {
    BorderColor::all(Color::srgba_u8(d.border[0], d.border[1], d.border[2], 96))
}

pub fn panel_bg(d: &UiDef) -> BackgroundColor {
    BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], (d.panel_alpha * u8::MAX as f64) as u8))
}

pub fn modal_bg(d: &UiDef) -> BackgroundColor {
    BackgroundColor(Color::srgba_u8(d.panel[0], d.panel[1], d.panel[2], 255))
}

pub fn scrim_bg() -> BackgroundColor {
    BackgroundColor(Color::srgba_u8(6, 9, 14, 215))
}

pub fn text_color(d: &UiDef) -> Color {
    Color::srgb_u8(d.text[0], d.text[1], d.text[2])
}

pub fn modal_open(settings: &settings::Settings, help: Option<&hud::Help>) -> bool {
    settings.open || settings.closed_frame || help.is_some_and(|h| h.0)
}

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

fn scale(
    mut settings: ResMut<settings::Settings>,
    mut ui: ResMut<UiScale>,
    mut quality: Option<ResMut<crate::quality::Graphics>>,
    mut synced_cli: Local<bool>,
) {
    if !*synced_cli {
        *synced_cli = true;
        if let Some(q) = quality.as_deref_mut() {
            if settings.quality_overridden {
                if settings.quality != *q {
                    settings.quality = *q;
                }
            } else if *q != settings.quality {
                *q = settings.quality;
            }
        }
    } else if settings.is_changed() {
        if let Some(q) = quality.as_mut() {
            q.set_if_neq(settings.quality);
        }
    }
    if settings.is_changed() && ui.0 != settings.ui_scale as f32 {
        ui.0 = settings.ui_scale as f32;
    }
}

pub fn plugin(app: &mut App) {
    let playing = in_state(crate::AppState::Playing);
    app.add_plugins(FrameTimeDiagnosticsPlugin::default())
        .init_resource::<hud::Notice>()
        .init_resource::<video::Recording>()
        .init_resource::<hud::Debug>()
        .init_resource::<hud::Help>()
        .init_resource::<hud::HudVisible>()
        .init_resource::<cutaway::Cutaway>()
        .add_systems(Startup, hud::spawn_modals)
        .add_systems(OnEnter(crate::AppState::Playing), (hud::spawn, minimap::spawn))
        .add_systems(Update, (settings::keys, scale, hud::update_modals).chain())
        .add_systems(
            Update,
            (hud::toggle_help, hud::hint_clicks)
                .chain()
                .after(settings::keys)
                .before(crate::camera::controls::steer)
                .run_if(playing.clone()),
        )
        .add_systems(
            Update,
            (
                hud::toggle_debug,
                hud::toggle_hud,
                marks::keys,
                video::keys,
                minimap::settle,
            )
                .after(hud::hint_clicks)
                .run_if(playing.clone()),
        )
        .add_systems(Update, (minimap::follow, hud::update, cutaway::follow).after(crate::camera::controls::place).run_if(playing));
}

pub fn load_settings(d: &Defs) -> anyhow::Result<settings::Settings> {
    match settings::Settings::load(d) {
        Ok(s) => Ok(s),
        Err(e) => {
            eprintln!("{e:#}; using the default settings");
            settings::Settings::defaults(d)
        }
    }
}
