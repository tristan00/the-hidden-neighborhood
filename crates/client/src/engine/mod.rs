//! The render engine layer. One place owns how the world looks and how things get into it:
//!
//! * [`style`]: a `Style` (palette, materials, lighting, post effects) switchable at run time.
//! * [`source`]: a model registry; sources (procedural now, glTF later) sit behind one trait.
//! * [`anim`]: the animation interface, fed by the traversal design's locomotion states.
//! * [`crowd`]: merged batching with level of detail for numerous models.
//!
//! `docs/sandbox/engine.md` has the how-tos. Nothing outside this module needs editing to add a style, a
//! model source or an animator.

#![allow(dead_code)]

pub mod anim;
pub mod gait;
pub mod crowd;
pub mod look;
pub mod post;
pub mod source;
pub mod style;
pub mod styles;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod individual_tests;
#[cfg(test)]
mod gait_tests;
#[cfg(test)]
mod gait_pose_tests;

use bevy::prelude::*;

#[allow(unused_imports)]
pub use anim::{Animation, Animator, LocoIntent, LocoState};
pub use crowd::Crowd;
#[allow(unused_imports)]
pub use source::{ModelRegistry, ModelSource, SpawnCx};
#[allow(unused_imports)]
pub use style::{ActiveStyle, MatRole, Style, StyleLedger, StyleRegistry, StyleRole};

pub struct EnginePlugin;

impl Plugin for EnginePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(post::StylePostPlugin)
            .init_resource::<StyleRegistry>()
            .init_resource::<ActiveStyle>()
            .init_resource::<StyleLedger>()
            .init_resource::<ModelRegistry>()
            .init_resource::<Crowd>()
            .add_systems(
                Update,
                (anim::drive_animation.before(crate::models::animate_creatures), (gait::attach_gait, gait::drive_gait).chain().before(crate::models::animate_creatures), crowd::update_crowd, style::apply_style),
            );
    }
}

/// Start the engine with the named style (`--style`). Unknown names are an error the caller reports.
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
