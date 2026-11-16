//! Shared UI look: warm paper-note panels on a dark night scene. Features reuse these
//! so every panel reads as part of the same notebook.

use bevy::prelude::*;

pub const PANEL_BG: Color = Color::srgba(0.13, 0.10, 0.08, 0.78);
pub const INK: Color = Color::srgb(0.96, 0.89, 0.72);
pub const INK_DIM: Color = Color::srgb(0.70, 0.64, 0.52);
pub const WARN: Color = Color::srgb(0.98, 0.62, 0.36);

pub const TEXT_SIZE: f32 = 18.0;
pub const SMALL_SIZE: f32 = 14.0;

/// A panel node anchored to a screen corner by the caller.
pub fn panel() -> Node {
    Node {
        position_type: PositionType::Absolute,
        padding: UiRect::axes(Val::Px(14.0), Val::Px(10.0)),
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(4.0),
        border: UiRect::left(Val::Px(3.0)),
        ..default()
    }
}

pub fn panel_border() -> BorderColor {
    BorderColor::all(Color::srgb(0.85, 0.62, 0.30))
}

pub fn text(size: f32, color: Color) -> (TextFont, TextColor) {
    (TextFont { font_size: FontSize::Px(size), ..default() }, TextColor(color))
}
