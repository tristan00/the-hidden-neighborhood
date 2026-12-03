use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};

use crate::drive::Driver;
use crate::Settings;

impl Settings {
    pub fn screenshot_dir(&self) -> Option<&PathBuf> {
        self.screenshot.as_ref().filter(|p| p.extension().is_none())
    }
}

pub(crate) fn capture(commands: &mut Commands, path: PathBuf) {
    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
}

pub(crate) fn written(path: &Path, last_len: &mut u64) -> bool {
    let len = path.metadata().map_or(0, |m| m.len());
    if len > 0 && len == *last_len {
        true
    } else {
        *last_len = len;
        false
    }
}

pub(crate) fn timed_shots(
    settings: Res<Settings>,
    time: Res<Time>,
    driver: Option<Res<Driver>>,
    mut commands: Commands,
    mut single: Local<bool>,
    mut done: Local<Vec<usize>>,
) {
    if let (Some(path), false) = (&settings.screenshot, *single) {
        if settings.screenshot_dir().is_none() && time.elapsed_secs() >= settings.screenshot_at {
            *single = true;
            capture(&mut commands, path.clone());
        }
    }
    if settings.shots.is_empty() {
        return;
    }
    let now = match (&settings.script, &driver) {
        (Some(_), Some(d)) => d.clock,
        _ => time.elapsed_secs(),
    };
    for (i, (path, t)) in settings.shots.iter().enumerate() {
        if now >= *t && !done.contains(&i) {
            done.push(i);
            capture(&mut commands, path.clone());
        }
    }
}
