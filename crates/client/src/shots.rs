use std::path::{Path, PathBuf};

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use serde::Deserialize;

use crate::drive::Driver;
use crate::Settings;

#[derive(Deserialize, Clone, Debug)]
pub struct ShotSpec {
    pub out: PathBuf,
    pub x: f32,
    pub y: f32,
    pub eye: f32,
    #[serde(default)]
    pub heading: f32,
    #[serde(default)]
    pub pitch: f32,
    #[serde(default)]
    pub fov: Option<f32>,
    #[serde(default)]
    pub abs_z: bool,
    #[serde(default)]
    pub hour: Option<f32>,
}

#[derive(Resource, Default)]
pub struct ManifestState {
    pub specs: Vec<ShotSpec>,
    pub idx: usize,
    pub settle: u8,
    pub pipe_wait: f32,
    pub waiting: Option<(PathBuf, u64)>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn manifest_shots(
    mut settings: ResMut<Settings>,
    time: Res<Time>,
    shown: Res<crate::screen::Shown>,
    (grove, blocks): (Option<Res<crate::flora::Grove>>, Option<Res<crate::scene::Blocks>>),
    leaf_mats: Res<Assets<crate::flora::leaves::LeafMaterial>>,
    people_ready: Option<Res<crate::people::PeopleReady>>,
    pipelines_ready: Option<Res<crate::surface::PipelinesReady>>,
    mut pinned: Option<ResMut<crate::lighting::PinnedHour>>,
    mut state: Local<Option<ManifestState>>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(path) = settings.shot_manifest.clone() else { return };
    let st = state.get_or_insert_with(|| {
        let specs = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Vec<ShotSpec>>(&s).ok()).unwrap_or_default();
        ManifestState { specs, idx: 0, settle: 0, pipe_wait: 0.0, waiting: None }
    });
    if let Some((out, last_len)) = &mut st.waiting {
        if written(out, last_len) {
            st.waiting = None;
            st.idx += 1;
            st.settle = 0;
            st.pipe_wait = 0.0;
        }
        return;
    }
    let Some(spec) = st.specs.get(st.idx) else {
        exit.write(AppExit::Success);
        return;
    };
    if st.settle == 0 {
        settings.fixed_camera = Some((spec.x, spec.y, spec.eye));
        settings.fixed_abs_z = spec.abs_z;
        settings.heading = spec.heading;
        settings.cam_pitch = Some(spec.pitch);
        settings.cam_fov = spec.fov;
        if let Some(p) = pinned.as_mut() {
            p.0 = spec.hour;
        }
        if let Some(parent) = spec.out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::remove_file(&spec.out);
    }
    let pipes_ok = pipelines_ready.as_ref().is_none_or(|p| p.ready()) || st.pipe_wait >= 15.0;
    if !shown.ready() || !pipes_ok {
        if shown.ready() {
            st.pipe_wait += time.delta_secs();
        }
        st.settle = 1;
        return;
    }
    st.settle = st.settle.saturating_add(1);
    let flora_ready = grove.as_ref().is_none_or(|g| g.settled(&leaf_mats)) && blocks.is_none_or(|b| b.settled);
    let people_ok = people_ready.as_ref().is_none_or(|p| p.0);
    if st.settle >= 12 && ((flora_ready && people_ok) || st.settle >= 90) {
        capture(&mut commands, spec.out.clone());
        st.waiting = Some((spec.out.clone(), 0));
    }
}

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
