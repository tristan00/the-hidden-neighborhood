//! Per-feature UI. Each feature owns one file in this folder and exposes one `Plugin`;
//! `UiPlugin` just registers them, so feature tasks add a line here plus their own file and
//! never edit each other's UI. See ARCHITECTURE.md ("Client plugin pattern").

use bevy::prelude::*;

pub mod calls;
pub mod changes;
pub mod crew;
pub mod dens;
pub mod hud;
pub mod humans;
pub mod overhead;
pub mod schemes;
pub mod replay;
pub mod sabotage;
pub mod style;
pub mod survival;
pub mod tells;
pub mod tricks;

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        // One line per feature plugin:
        app.add_plugins((
            dens::DensUiPlugin,
            hud::HudPlugin,
            humans::HumansPlugin,
            overhead::OverheadPlugin,
            replay::ReplayUiPlugin,
            survival::SurvivalUiPlugin,
            crew::CrewUiPlugin,
            calls::CallsUiPlugin,
            tricks::TricksUiPlugin,
            schemes::SchemesUiPlugin,
            sabotage::SabotageUiPlugin,
        ));
    }
}
