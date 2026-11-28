
use bevy::prelude::*;

pub struct Swatch {
    pub hex: &'static str,
}

impl Swatch {
    pub fn colour(&self) -> Color {
        Color::from(Srgba::hex(self.hex).expect("a valid hex colour"))
    }
}

pub struct Tint {
    pub rgb: [f32; 3],
}

impl Tint {
    pub fn colour(&self) -> Color {
        Color::linear_rgb(self.rgb[0], self.rgb[1], self.rgb[2])
    }
}

const fn swatch(hex: &'static str) -> Swatch {
    Swatch { hex }
}
const fn tint(rgb: [f32; 3]) -> Tint {
    Tint { rgb }
}

pub const INK: Swatch = swatch("#26231F");
pub const GRASS_LIT: Swatch = swatch("#647A3C");
pub const GRASS_SHADE: Swatch = swatch("#46582F");
pub const PAVEMENT: Swatch = swatch("#E4E0D6");
pub const CONCRETE: Swatch = swatch("#A8A49B");
pub const ASPHALT: Swatch = swatch("#48494B");
pub const ROAD: Swatch = swatch("#6A6A6A");
pub const WALL_PERIWINKLE: Swatch = swatch("#8D9BB8");
pub const WALL_CORAL: Swatch = swatch("#C27467");
pub const WALL_BUTTER: Swatch = swatch("#E1C78E");
pub const FENCE_WOOD: Swatch = swatch("#A47852");
pub const WATER: Swatch = swatch("#3F5F5E");
pub const CANOPY: Swatch = swatch("#4A6430");
pub const SKY_HORIZON: Swatch = swatch("#D6E6F5");
pub const SKY_TOP: Swatch = swatch("#6FA8E0");
pub const WINDOW_GLASS: Swatch = swatch("#2F3B44");
pub const WINDOW_GLOW: Swatch = swatch("#FFD27A");
pub const GAP_RIM: Swatch = swatch("#F2EEE4");
pub const WAY_IN: Swatch = swatch("#FFC857");

pub const MAP_TINT: Tint = tint([1.0, 1.0, 1.0]);
pub const ANIMAL_TINT: Tint = tint([1.0, 1.0, 1.0]);
pub const WATER_TINT: Tint = tint([1.0, 1.0, 1.0]);
pub const SUN_TINT: Tint = tint([1.0, 0.97, 0.9]);
pub const AMBIENT_TINT: Tint = tint([0.97, 0.99, 1.03]);
pub const SKY_MIX: Tint = tint([0.9, 1.0, 1.15]);
pub const SKY_ZENITH: Tint = tint([0.55, 0.70, 1.0]);
pub const SHADE: Tint = tint([0.98, 0.98, 1.02]);
pub const LIGHT: Tint = tint([1.03, 1.0, 0.96]);
pub const LIFT: Tint = tint([0.1, 0.1, 0.11]);

pub const RAMP_STEPS: f32 = 4.0;
pub const RAMP_SOFTNESS: f32 = 0.14;
pub const RAMP_MIX: f32 = 0.45;
pub const RAMP_FLOOR: f32 = 0.42;
pub const OUTLINE_PX: f32 = 1.0;
pub const OUTLINE_THRESHOLD: f32 = 0.1;
pub const OUTLINE_FADE_NEAR_M: f32 = 45.0;
pub const OUTLINE_FADE_FAR_M: f32 = 170.0;
pub const SKY_PULL: f32 = 0.4;
pub const NIGHT_AMBIENT: f32 = 2.6;
pub const DAY_SUN: f32 = 0.95;
pub const ANIMAL_GLOW: f32 = 0.008;
