//! Offline frames: each view rendered into an image (no window) and written as a PNG, one after
//! the other, then the program ends. A frame is captured once every pipeline the engine compiles in
//! the background is ready and has been for `settle_frames` frames (defs/render/light.toml).

use crate::cam::Cam;
use crate::defs::Defs;
use crate::Lens;
use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::render::{Render, RenderApp, RenderSystems};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// one frame to write: where, from which camera, with which field of view
pub struct Shot {
    pub out: PathBuf,
    pub cam: Cam,
    pub fov: f64,
}

#[derive(Resource)]
pub struct Shots {
    pub list: Vec<Shot>,
    next: usize,
    settled: u32,
    /// set when the frame asked for has been written (or failed)
    written: Option<Arc<AtomicBool>>,
    pub failures: Arc<Mutex<Vec<String>>>,
}

impl Shots {
    pub fn new(list: Vec<Shot>) -> Shots {
        Shots { list, next: 0, settled: 0, written: None, failures: Arc::new(Mutex::new(vec![])) }
    }
}

/// the image the camera draws into
#[derive(Resource)]
pub struct Target(pub Handle<Image>);

/// whether no pipeline is still compiling (set from the render world)
#[derive(Resource, Clone, Default)]
pub struct PipelinesReady(Arc<AtomicBool>);

fn track(cache: Res<PipelineCache>, ready: Res<PipelinesReady>) {
    ready.0.store(cache.waiting_pipelines().next().is_none(), Ordering::Relaxed);
}

pub fn plugin(app: &mut App) {
    let ready = PipelinesReady::default();
    app.insert_resource(ready.clone()).add_systems(Update, step);
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.insert_resource(ready).add_systems(Render, track.in_set(RenderSystems::Prepare));
    }
}

fn write(shot: &ScreenshotCaptured, out: &PathBuf) -> anyhow::Result<()> {
    let img = shot.image.clone().try_into_dynamic()?;
    if let Some(d) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d)?;
    }
    img.to_rgb8().save(out)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn step(
    mut shots: ResMut<Shots>,
    ready: Res<PipelinesReady>,
    target: Res<Target>,
    defs: Res<Defs>,
    lens: Res<Lens>,
    mut cams: Query<(&mut Transform, &mut Projection, &mut bevy::pbr::DistanceFog), With<Camera3d>>,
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
    }
    let Some(shot) = shots.list.get(shots.next).map(|s| Shot { out: s.out.clone(), cam: s.cam, fov: s.fov }) else {
        let failed = !shots.failures.lock().map(|f| f.is_empty()).unwrap_or(false);
        exit.write(if failed { AppExit::error() } else { AppExit::Success });
        return;
    };
    let c = &defs.camera;
    for (mut t, mut p, mut fog) in &mut cams {
        *t = shot.cam.transform(c.top_height);
        *p = shot.cam.projection(shot.fov, c.near, lens.far, c.top_height);
        *fog = crate::light::fog(&defs.light, shot.cam.top.is_some());
    }
    shots.settled = if ready.0.load(Ordering::Relaxed) { shots.settled + 1 } else { 0 };
    if shots.settled <= defs.light.settle_frames {
        return;
    }
    let written = Arc::new(AtomicBool::new(false));
    let (flag, out, failures) = (written.clone(), shot.out.clone(), shots.failures.clone());
    commands.spawn(Screenshot::image(target.0.clone())).observe(move |shot: On<ScreenshotCaptured>| {
        match write(&shot, &out) {
            Ok(()) => println!("{}", out.display()),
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
