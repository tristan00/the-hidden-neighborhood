pub mod anim;
pub mod chain;
pub mod gait;
pub mod lab;
pub mod look;
pub mod source;
pub mod splash;
pub mod style;
pub mod track;

use bevy::prelude::*;

pub use anim::{LocoIntent, LocoState};
pub use source::ModelRegistry;
pub use style::{MatRole, StyleRole};

pub struct EnginePlugin;

impl Plugin for EnginePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((crate::surface::SurfacePlugin, crate::people::PeoplePlugin))
            .init_resource::<ModelRegistry>()
            .init_resource::<crate::creature::Nursery>()
            .init_resource::<track::Behind>()
            .init_resource::<splash::Looks>()
            .add_systems(
                Update,
                (
                    crate::creature::grow.run_if(crate::creature::expecting),
                    anim::drive_animation.before(crate::models::animate_creatures),
                    (gait::attach_gait, gait::drive_gait).chain().before(crate::models::animate_creatures),
                    splash::splash,
                    style::skin_fresh,
                    crate::signs::light_signs,
                )
                    .run_if(in_state(crate::screen::AppPhase::World)),
            );
    }
}
