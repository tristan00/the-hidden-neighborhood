use bevy::prelude::*;

pub struct Swatch {
    pub hex: &'static str,
}

impl Swatch {
    pub fn colour(&self) -> Color {
        Color::from(Srgba::hex(self.hex).expect("a valid hex colour"))
    }
}

const fn swatch(hex: &'static str) -> Swatch {
    Swatch { hex }
}

pub const INK: Swatch = swatch("#26231F");
pub const GRASS_LIT: Swatch = swatch("#5C7040");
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
pub const SKY_HORIZON: Swatch = swatch("#D6E6F5");
pub const WINDOW_GLASS: Swatch = swatch("#2F3B44");
pub const WINDOW_GLOW: Swatch = swatch("#FFD27A");
pub const GAP_RIM: Swatch = swatch("#F2EEE4");
pub const WAY_IN: Swatch = swatch("#FFC857");
