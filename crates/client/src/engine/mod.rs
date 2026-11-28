
#![allow(dead_code)]

pub mod anim;
pub mod gait;
pub mod crowd;
pub mod look;
pub mod post;
pub mod source;
pub mod style;
pub mod styles;

use bevy::prelude::*;

#[allow(unused_imports)]
pub use anim::{intent_of_body, Animation, Animator, LocoIntent, LocoState};
pub use crowd::Crowd;
#[allow(unused_imports)]
pub use source::{ModelRegistry, ModelSource, SpawnCx};
#[allow(unused_imports)]
pub use style::{ActiveStyle, MatRole, Style, StyleLedger, StyleRegistry, StyleRole};

pub struct EnginePlugin;

impl Plugin for EnginePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((post::StylePostPlugin, crate::surface::SurfacePlugin))
            .init_resource::<StyleRegistry>()
            .init_resource::<ActiveStyle>()
            .init_resource::<StyleLedger>()
            .init_resource::<ModelRegistry>()
            .init_resource::<Crowd>()
            .add_systems(
                Update,
                (anim::drive_animation.before(crate::models::animate_creatures), (gait::attach_gait, gait::drive_gait).chain().before(crate::models::animate_creatures), crowd::update_crowd, style::apply_style, crate::signs::light_signs),
            );
    }
}

pub fn select_style(app: &mut App, id: &str) -> Result<(), String> {
    let style = app
        .world()
        .resource::<StyleRegistry>()
        .get(id)
        .cloned()
        .ok_or_else(|| format!("unknown style '{id}'"))?;
    app.world_mut().resource_mut::<ActiveStyle>().0 = style;
    Ok(())
}
