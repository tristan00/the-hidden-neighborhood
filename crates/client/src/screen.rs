use std::sync::Arc;

use bevy::prelude::*;
use bevy::window::{MonitorSelection, PresentMode, WindowMode, WindowResolution};

use crate::Settings;

#[derive(Resource, Clone, Default)]
pub struct SharedPipeline(pub Arc<place::Pipeline>);

#[derive(States, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum AppPhase {
    #[default]
    Menu,
    World,
}

#[derive(Component)]
pub struct Persistent;

pub fn plugins(title: &str, s: &Settings) -> impl PluginGroup {
    let scripted = s.scripted();
    let mut wgpu = bevy::render::settings::WgpuSettings { memory_hints: bevy::render::settings::MemoryHints::MemoryUsage, ..default() };
    if s.trace.is_some() && s.shots.is_empty() {
        wgpu.backends = None;
    }
    DefaultPlugins.set(bevy::render::RenderPlugin { render_creation: wgpu.into(), ..default() }).set(bevy::window::WindowPlugin {
        primary_window: Some(Window {
            title: title.into(),
            resolution: if scripted {
                let (w, h) = s.capture_size.unwrap_or((1600, 900));
                WindowResolution::new(w, h).with_scale_factor_override(1.0)
            } else {
                default()
            },
            mode: if scripted { WindowMode::Windowed } else { WindowMode::BorderlessFullscreen(MonitorSelection::Current) },
            present_mode: if s.no_vsync { PresentMode::AutoNoVsync } else { default() },
            visible: !scripted,
            resize_constraints: bevy::window::WindowResizeConstraints { min_width: 960.0, min_height: 600.0, ..default() },
            ..default()
        }),
        ..default()
    })
}

pub struct ScreenPlugin;

impl Plugin for ScreenPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Shown>()
            .init_resource::<SharedPipeline>()
            .add_plugins((crate::prefs::PrefsPlugin, crate::capture::CapturePlugin))
            .add_systems(Startup, cover)
            .add_systems(Update, (toggle_fullscreen, uncover));
    }
}

#[derive(Resource, Default)]
pub struct Shown(u32);

impl Shown {
    pub fn ready(&self) -> bool {
        self.0 >= STEADY_FRAMES
    }
}

const STEADY_FRAMES: u32 = 4;
const STEADY_S: f32 = 0.05;
const COVER_S: f32 = 12.0;

#[derive(Component)]
struct Cover;

fn cover(mut commands: Commands, settings: Res<Settings>) {
    if !settings.scripted() && !settings.menu {
        let node = Node { width: Val::Percent(100.0), height: Val::Percent(100.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() };
        commands.spawn((
            Cover,
            Persistent,
            node,
            GlobalZIndex(100),
            BackgroundColor(Color::srgb(0.03, 0.035, 0.05)),
            children![(Text::new("Loading"), crate::ui::style::text(crate::ui::style::SMALL_SIZE, crate::ui::style::INK))],
        ));
    }
}

fn uncover(time: Res<Time<Real>>, mut shown: ResMut<Shown>, cover: Query<Entity, With<Cover>>, mut commands: Commands) {
    if shown.ready() {
        return;
    }
    shown.0 = if time.elapsed_secs() > COVER_S { STEADY_FRAMES } else if time.delta_secs() < STEADY_S { shown.0 + 1 } else { 0 };
    if shown.ready() {
        cover.iter().for_each(|e| commands.entity(e).despawn());
    }
}

fn toggle_fullscreen(keys: Res<ButtonInput<KeyCode>>, mut prefs: ResMut<crate::prefs::Prefs>) {
    let alt_enter = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) && keys.just_pressed(KeyCode::Enter);
    if keys.just_pressed(KeyCode::F11) || alt_enter {
        prefs.fullscreen = !prefs.fullscreen;
    }
}
