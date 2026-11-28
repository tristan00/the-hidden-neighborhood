use bevy::prelude::*;
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode, WindowResolution};

use crate::Settings;

pub fn plugins(title: &str, s: &Settings) -> impl PluginGroup {
    let scripted = s.scripted();
    DefaultPlugins.set(bevy::window::WindowPlugin {
        primary_window: Some(Window {
            title: title.into(),
            resolution: if scripted { let (w, h) = s.capture_size.unwrap_or((1600, 900)); WindowResolution::new(w, h).with_scale_factor_override(1.0) } else { default() },
            mode: if scripted { WindowMode::Windowed } else { WindowMode::BorderlessFullscreen(MonitorSelection::Current) },
            present_mode: if s.no_vsync { PresentMode::AutoNoVsync } else { default() },
            visible: !scripted,
            ..default()
        }),
        ..default()
    })
}

pub struct ScreenPlugin;

impl Plugin for ScreenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, toggle_fullscreen);
    }
}

fn toggle_fullscreen(keys: Res<ButtonInput<KeyCode>>, mut window: Query<&mut Window, With<PrimaryWindow>>) {
    let alt_enter = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) && keys.just_pressed(KeyCode::Enter);
    let Ok(mut w) = window.single_mut() else { return };
    if keys.just_pressed(KeyCode::F11) || alt_enter {
        w.mode = match w.mode {
            WindowMode::Windowed => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
            _ => WindowMode::Windowed,
        };
    }
}
