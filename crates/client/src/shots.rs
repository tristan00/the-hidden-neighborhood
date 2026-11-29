use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};

use crate::Settings;

impl Settings {
    pub fn screenshot_dir(&self) -> Option<&std::path::PathBuf> {
        self.screenshot.as_ref().filter(|p| p.extension().is_none())
    }
}

pub(crate) fn single_shot(settings: Res<Settings>, time: Res<Time>, mut commands: Commands, mut done: Local<bool>) {
    if let (Some(path), false) = (&settings.screenshot, *done) {
        if settings.screenshot_dir().is_none() && time.elapsed_secs() >= settings.screenshot_at {
            *done = true;
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path.clone()));
        }
    }
}
