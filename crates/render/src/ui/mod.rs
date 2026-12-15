//! The window's interface (defs/render/ui.toml): the what-is-here readout and debug overlay, the
//! minimap and the whole map, the cutaway of the game view, screenshots and marks, the settings
//! screen. Only the window has it: offline frames draw none of it.

pub mod cutaway;
pub mod hud;
pub mod marks;
pub mod minimap;
pub mod settings;
pub mod video;

use crate::defs::Defs;
use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
use bevy::prelude::*;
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

/// true whenever a blocking modal screen (settings or controls help) is open or just dismissed
pub fn modal_open(settings: &settings::Settings, help: Option<&hud::Help>) -> bool {
    settings.open || settings.closed_frame || help.is_some_and(|h| h.0)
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
        .add_systems(Update, settings::keys.before(crate::camera::controls::steer))
        .add_systems(
            Update,
            (hud::toggle_debug, hud::toggle_help, hud::toggle_hud, marks::keys, video::keys, minimap::follow, minimap::settle, cutaway::follow, hud::update, scale)
                .after(settings::keys),
        );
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
