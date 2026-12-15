//! Offline frames: each pose rendered into an image (no window, no interface, no cutaway, every
//! chunk at full detail) under its own time and weather, written as a PNG, one after the other,
//! then the program ends. A frame is captured once every pipeline the engine compiles in the
//! background is ready and has been for `settle_frames` frames (defs/render/window.toml). Each
//! frame's line reports the sun, the exposure, the lamps and its clipped pixels; with --bench the
//! frame times of N more frames are reported too. A frame that cannot be written fails the run.

pub mod args;
pub mod figures;
pub mod sheet;

use crate::camera::Cam;
use crate::defs::Defs;
use crate::light::{self, Conditions, Lighting};
use crate::stream::stats::{clipped, frame_times, Stats};
use crate::{Lens, TheMap};
use args::When;
use bevy::anti_alias::taa::TemporalAntiAliasing;
use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::render::{Render, RenderApp, RenderSystems};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// one frame to write: where, from which camera, with which field of view, when
#[derive(Clone)]
pub struct Shot {
    pub out: PathBuf,
    pub cam: Cam,
    pub fov: f64,
    pub when: When,
}

#[derive(Resource)]
pub struct Shots {
    pub list: Vec<Shot>,
    next: usize,
    settled: u32,
    bench: u32,
    times: Vec<f64>,
    /// set when the frame asked for has been written (or failed)
    written: Option<Arc<AtomicBool>>,
    pub failures: Arc<Mutex<Vec<String>>>,
}

impl Shots {
    pub fn new(list: Vec<Shot>, bench: u32) -> Shots {
        Shots { list, next: 0, settled: 0, bench, times: vec![], written: None, failures: Arc::new(Mutex::new(vec![])) }
    }
}

/// the image the camera draws into
#[derive(Resource)]
pub struct Target(pub Handle<Image>);

/// whether no pipeline is still compiling (set from the render world)
#[derive(Resource, Clone, Default)]
pub struct PipelinesReady(pub Arc<AtomicBool>);

fn track(cache: Res<PipelineCache>, ready: Res<PipelinesReady>) {
    ready.0.store(cache.waiting_pipelines().next().is_none(), Ordering::Relaxed);
}

/// register pipeline readiness tracking for headless capture (offline shots and scripted headless runs)
pub fn track_pipelines(app: &mut App) {
    let ready = PipelinesReady::default();
    app.insert_resource(ready.clone());
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.insert_resource(ready).add_systems(Render, track.in_set(RenderSystems::Prepare));
    }
}

pub fn plugin(app: &mut App) {
    track_pipelines(app);
    app.add_systems(Update, step);
}

pub(crate) fn write(shot: &ScreenshotCaptured, out: &PathBuf, s: &crate::stream::StreamDef) -> anyhow::Result<f64> {
    let img = shot.image.clone().try_into_dynamic()?.to_rgb8();
    if let Some(d) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d)?;
    }
    img.save(out)?;
    Ok(clipped(img.as_raw(), s))
}

#[allow(clippy::too_many_arguments)]
fn step(
    mut shots: ResMut<Shots>,
    ready: Res<PipelinesReady>,
    target: Res<Target>,
    defs: Res<Defs>,
    lens: Res<Lens>,
    map: Res<TheMap>,
    lighting: Res<Lighting>,
    stats: Res<Stats>,
    time: Res<Time<Real>>,
    conditions: Option<Res<Conditions>>,
    mut cams: Query<(&mut Transform, &mut Projection, &mut TemporalAntiAliasing), With<Camera3d>>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    if let Some(w) = &shots.written {
        if !w.load(Ordering::Relaxed) {
            return;
        }
        shots.written = None;
        shots.next += 1;
        shots.settled = 0;
        shots.times.clear();
    }
    let Some(shot) = shots.list.get(shots.next).cloned() else {
        let failed = !shots.failures.lock().map(|f| f.is_empty()).unwrap_or(false);
        exit.write(if failed { AppExit::error() } else { AppExit::Success });
        return;
    };
    if shots.settled == 0 {
        let w = &shot.when;
        match light::conditions(&defs, &map.0.meta, w.day, w.hour, w.utc.as_deref(), w.weather.as_deref()) {
            Ok(c) => {
                if conditions.as_deref() != Some(&c) {
                    commands.insert_resource(c);
                }
            }
            Err(e) => {
                eprintln!("{}: {e:#}", shot.out.display());
                if let Ok(mut f) = shots.failures.lock() {
                    f.push(shot.out.display().to_string());
                }
                shots.next += 1;
                return;
            }
        }
        let c = &defs.camera;
        for (mut t, mut p, mut taa) in &mut cams {
            *t = shot.cam.transform(c.top_height);
            *p = shot.cam.projection(shot.fov, c.near, lens.far, c.top_height);
            // a new pose: the history of the last one must not bleed into this one
            taa.reset = true;
        }
    }
    shots.settled = if ready.0.load(Ordering::Relaxed) { shots.settled + 1 } else { 1 };
    if shots.settled <= defs.window.settle_frames {
        return;
    }
    if (shots.times.len() as u32) < shots.bench {
        let dt = time.delta_secs_f64();
        shots.times.push(dt);
        return;
    }
    let written = Arc::new(AtomicBool::new(false));
    let (flag, out, failures) = (written.clone(), shot.out.clone(), shots.failures.clone());
    let l = *lighting;
    let bench = frame_times(&shots.times, defs.stream.percentile).map(|[mean, median, p, worst]| format!("; frame times (s) mean {mean:.4}, median {median:.4}, at the {} quantile {p:.4}, worst {worst:.4}", defs.stream.percentile)).unwrap_or_default();
    let line = format!("sun {:.1} deg up at {:.0} deg, daylight {:.0} lux, EV100 {:.2}, lamps {}, moon {:.1} deg up, {:.2} lit; {}{bench}", l.elevation, l.azimuth, l.daylight_lux, l.ev100, if l.lamps_on { "on" } else { "off" }, l.moon.elevation, l.moon.lit, stats.line(&defs.stream));
    let sd = defs.stream.clone();
    commands.spawn(Screenshot::image(target.0.clone())).observe(move |shot: On<ScreenshotCaptured>| {
        match write(&shot, &out, &sd) {
            Ok(clip) => println!("{}: {line}; clipped pixels {clip:.4}", out.display()),
            Err(e) => {
                eprintln!("writing {}: {e:#}", out.display());
                if let Ok(mut f) = failures.lock() {
                    f.push(out.display().to_string());
                }
            }
        }
        flag.store(true, Ordering::Relaxed);
    });
    shots.written = Some(written);
}
