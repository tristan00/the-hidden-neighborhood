//! Overhead planning view: Tab or M toggles a hand-drawn blueprint of what the player knows.
//!
//! It is a picture, not a world: there is nothing to click, no unit is selectable and no command
//! is issued from it. While it is open the animal stands still (see `input.rs`), the notebook
//! stops taking notes (see `knowledge.rs`), and every tell and 3D marker is covered, so the
//! blueprint shows remembered, never live, positions. Mouse wheel zooms, dragging pans.

use bevy::asset::RenderAssetUsages;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::PrimaryWindow;

use super::style::*;
use crate::blueprint::{self, View};
use crate::knowledge::Knowledge;
use crate::session::Session;
use crate::Settings;

/// Size of the blueprint texture, pixels.
const TEX_W: usize = 1600;
const TEX_H: usize = 900;
/// Drawn above the 3D scene and its floating notes, below the HUD panels.
pub const OVERHEAD_Z: i32 = 5;
pub const HUD_Z: i32 = 10;

/// Whether the overhead view is open, and where it is looking.
#[derive(Resource, Default, Clone, Debug)]
pub struct Overhead {
    pub on: bool,
    /// `None` = the whole map; otherwise the (centre, pixels per metre) the player panned/zoomed to.
    view: Option<(Vec2, f32)>,
    /// Redraw needed.
    dirty: bool,
}

pub struct OverheadPlugin;

impl Plugin for OverheadPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Overhead>()
            .add_systems(Startup, spawn_overhead)
            .add_systems(Update, (toggle, navigate, redraw, show_tricks).chain());
    }
}

#[derive(Component)]
struct OverheadRoot;
#[derive(Component)]
struct BlueprintImage;
#[derive(Component)]
struct ScaleText;
#[derive(Resource)]
struct BlueprintTexture(Handle<Image>);

fn spawn_overhead(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let image = Image::new(
        Extent3d { width: TEX_W as u32, height: TEX_H as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        vec![0; TEX_W * TEX_H * 4],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    let handle = images.add(image);
    commands.insert_resource(BlueprintTexture(handle.clone()));
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgb(0.055, 0.14, 0.25)),
            GlobalZIndex(OVERHEAD_Z),
            Visibility::Hidden,
            OverheadRoot,
        ))
        .with_children(|p| {
            p.spawn((Node { width: Val::Px(TEX_W as f32), height: Val::Px(TEX_H as f32), ..default() }, ImageNode::new(handle), BlueprintImage));
            p.spawn((
                Node { top: Val::Px(16.0), left: Val::Percent(50.0), margin: UiRect::left(Val::Px(-290.0)), width: Val::Px(580.0), ..panel() },
                BackgroundColor(PANEL_BG),
                panel_border(),
            ))
            .with_children(|p| {
                p.spawn((Text::new("BLUEPRINT - what you know, not what is happening"), text(TEXT_SIZE, INK)));
                p.spawn((Text::new("Only places you have seen. Everything else is fog."), text(SMALL_SIZE, INK_DIM)));
            });
            // Above the sabotage panel in the bottom-right corner.
            p.spawn((Node { right: Val::Px(16.0), bottom: Val::Px(96.0), ..panel() }, BackgroundColor(PANEL_BG), panel_border())).with_children(|p| {
                for line in [
                    "ring: a person you saw (faint = a while ago)",
                    "square: a dog    triangle: a cat",
                    "dashed ring: how far they may have wandered",
                    "house: a den    diamond: a cache    amber box: a bin",
                    "amber double ring: scheme target    arrow + flag: escape route",
                    "square raider  ring lookout  triangle carrier  cross distraction",
                    "green wash: your territory (it spreads as crew settle)",
                    "Tab / M  back to the street    wheel  zoom    drag  pan",
                ] {
                    p.spawn((Text::new(line), text(SMALL_SIZE, INK_DIM)));
                }
                p.spawn((Text::new(""), text(SMALL_SIZE, INK), ScaleText));
            });
            // What the animal is learning: each trick under way and how far along, each one known.
            p.spawn((Node { left: Val::Px(16.0), top: Val::Px(120.0), max_width: Val::Px(300.0), ..panel() }, BackgroundColor(PANEL_BG), panel_border())).with_children(|p| {
                p.spawn((Text::new("TRICKS - learned by doing and by watching the crew"), text(SMALL_SIZE, INK)));
                p.spawn((Text::new(""), text(SMALL_SIZE, INK_DIM), TrickLines));
            });
        });
}

/// The overhead view's trick list (`ui::tricks::progress_lines`).
#[derive(Component)]
struct TrickLines;

fn show_tricks(overhead: Res<Overhead>, session: Res<Session>, mut q: Query<&mut Text, With<TrickLines>>) {
    if !overhead.on {
        return;
    }
    let w = session.sim().world();
    let lines = super::tricks::progress_lines(&w.modules.tricks, w.shared.species.data_id());
    let body = if lines.is_empty() { "Nothing yet. Linger where food is, get spotted and get away, watch the crew.".to_string() } else { lines.join("
") };
    for mut t in &mut q {
        if **t != body {
            **t = body.clone();
        }
    }
}

fn toggle(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    time: Res<Time>,
    mut overhead: ResMut<Overhead>,
    mut auto: Local<bool>,
    mut root: Query<&mut Visibility, With<OverheadRoot>>,
) {
    let mut flip = keys.just_pressed(KeyCode::Tab) || keys.just_pressed(KeyCode::KeyM);
    // `--overhead` opens the view at start, or just before the `--screenshot` picture is taken.
    if settings.overhead && !*auto {
        let at = if settings.screenshot.is_some() { (settings.screenshot_at - 1.5).max(0.0) } else { 0.0 };
        if time.elapsed_secs() >= at {
            *auto = true;
            flip |= !overhead.on;
        }
    }
    if flip {
        overhead.on = !overhead.on;
        overhead.view = None;
        overhead.dirty = true;
    }
    if let Ok(mut v) = root.single_mut() {
        *v = if overhead.on { Visibility::Inherited } else { Visibility::Hidden };
    }
}

fn current_view(o: &Overhead, session: &Session) -> View {
    let map = session.sim().map();
    let fit = View::fit(map, TEX_W, TEX_H);
    match o.view {
        Some((c, s)) => View { cx: c.x, cy: c.y, scale: s, ..fit },
        None => fit,
    }
}

fn navigate(
    mut overhead: ResMut<Overhead>,
    session: Res<Session>,
    scroll: Res<AccumulatedMouseScroll>,
    motion: Res<AccumulatedMouseMotion>,
    mouse: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<PrimaryWindow>>,
) {
    if !overhead.on {
        return;
    }
    let dragging = mouse.pressed(MouseButton::Left) || mouse.pressed(MouseButton::Right);
    if scroll.delta.y == 0.0 && !(dragging && motion.delta != Vec2::ZERO) {
        return;
    }
    let fit = View::fit(session.sim().map(), TEX_W, TEX_H);
    let mut v = current_view(&overhead, &session);
    v.scale = (v.scale * 1.18f32.powf(scroll.delta.y)).clamp(fit.scale * 0.8, fit.scale * 8.0);
    if dragging {
        // Window pixels -> texture pixels -> metres.
        let k = window.single().map_or(1.0, |w| 1.0 / (w.width() / TEX_W as f32).min(w.height() / TEX_H as f32).max(0.01));
        v.cx -= motion.delta.x * k / v.scale;
        v.cy += motion.delta.y * k / v.scale;
    }
    let map = session.sim().map();
    v.cx = v.cx.clamp(0.0, map.width);
    v.cy = v.cy.clamp(0.0, map.height);
    overhead.view = Some((Vec2::new(v.cx, v.cy), v.scale));
    overhead.dirty = true;
}

#[allow(clippy::too_many_arguments)]
fn redraw(
    mut overhead: ResMut<Overhead>,
    session: Res<Session>,
    knowledge: Res<Knowledge>,
    dens: Res<super::dens::DenOverlay>,
    tex: Res<BlueprintTexture>,
    mut images: ResMut<Assets<Image>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut image_node: Query<&mut Node, With<BlueprintImage>>,
    mut scale_text: Query<&mut Text, With<ScaleText>>,
    plan: Res<super::schemes::SchemeOverlay>,
    mut drawn: Local<(u64, u64, u64, u64)>,
) {
    if !overhead.on {
        return;
    }
    // Contain the texture in the window, keeping its aspect ratio.
    if let (Ok(w), Ok(mut n)) = (window.single(), image_node.single_mut()) {
        let k = (w.width() / TEX_W as f32).min(w.height() / TEX_H as f32);
        n.width = Val::Px(TEX_W as f32 * k);
        n.height = Val::Px(TEX_H as f32 * k);
    }
    let tick = session.sim().world().shared.tick;
    // Marker ages tick over once a second; knowledge itself is frozen while the view is open.
    let stamp = (knowledge.revision, tick / 20, dens.revision, plan.revision);
    if !overhead.dirty && *drawn == stamp {
        return;
    }
    overhead.dirty = false;
    *drawn = stamp;
    let view = current_view(&overhead, &session);
    let pixels = blueprint::draw(session.sim().map(), &knowledge, &view, tick, &dens.cells, &plan.overlay);
    if let Some(mut img) = images.get_mut(&tex.0) {
        img.data = Some(pixels);
    }
    if let Ok(mut t) = scale_text.single_mut() {
        **t = format!("ruled bar = {} m", blueprint::scale_bar_metres(&view));
    }
}
