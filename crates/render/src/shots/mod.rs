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

#[derive(Clone)]
pub struct Shot {
    pub out: PathBuf,
    pub cam: Cam,
    pub fov: f64,
    pub when: When,
    pub motion_s: Option<f64>,
}

#[derive(Resource)]
pub struct Shots {
    pub list: Vec<Shot>,
    next: usize,
    settled: u32,
    bench: u32,
    bench_out: Option<PathBuf>,
    times: Vec<f64>,
    all_times: Vec<f64>,
    views: Vec<serde_json::Value>,
    bench_written: bool,
    written: Option<Arc<AtomicBool>>,
    pub failures: Arc<Mutex<Vec<String>>>,
}

impl Shots {
    pub fn new(list: Vec<Shot>, bench: u32) -> Shots {
        let argv: Vec<String> = std::env::args().skip(1).collect();
        let bench_out = if bench > 0 { args::bench_out_arg(&argv) } else { None };
        Shots {
            list,
            next: 0,
            settled: 0,
            bench,
            bench_out,
            times: vec![],
            all_times: vec![],
            views: vec![],
            bench_written: false,
            written: None,
            failures: Arc::new(Mutex::new(vec![])),
        }
    }

    #[cfg(test)]
    pub fn with_bench_out(mut self, out: Option<PathBuf>) -> Self {
        self.bench_out = out;
        self
    }

    pub fn current_cam(&self) -> Option<[f64; 2]> {
        self.list.get(self.next).map(|s| [s.cam.x, s.cam.y])
    }
}

pub(crate) fn bench_metrics(times: &[f64]) -> Option<serde_json::Value> {
    let [mean_s, median_s, p95_s, worst_s] = frame_times(times, 0.95)?;
    let ms = |s: f64| s * 1000.0;
    let fps = |s: f64| if s > 1e-9 { 1.0 / s } else { 0.0 };
    Some(serde_json::json!({
        "frames": times.len(),
        "mean_ms": ms(mean_s),
        "median_ms": ms(median_s),
        "p95_ms": ms(p95_s),
        "worst_ms": ms(worst_s),
        "mean_fps": fps(mean_s),
        "p95_fps": fps(p95_s),
    }))
}

fn write_bench_out(path: &PathBuf, all_times: &[f64], views: &[serde_json::Value], stats: &Stats) -> anyhow::Result<()> {
    let mut summary = bench_metrics(all_times).ok_or_else(|| anyhow::anyhow!("no benchmark frame timings recorded"))?;
    if let Some(obj) = summary.as_object_mut() {
        obj.insert("triangles".into(), serde_json::json!(stats.triangles));
        obj.insert("draws".into(), serde_json::json!(stats.draws));
        obj.insert("build_s".into(), serde_json::json!(stats.build_s));
        if !views.is_empty() {
            obj.insert("views".into(), serde_json::Value::Array(views.to_vec()));
        }
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(&summary)?)?;
    Ok(())
}

#[derive(Resource)]
pub struct Target(pub Handle<Image>);

#[derive(Resource, Clone, Default)]
pub struct PipelinesReady(pub Arc<AtomicBool>);

fn track(cache: Res<PipelineCache>, ready: Res<PipelinesReady>) {
    ready.0.store(cache.waiting_pipelines().next().is_none(), Ordering::Relaxed);
}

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
pub(crate) fn step(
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
    mut cams: Query<(&mut Transform, &mut Projection, Option<&mut TemporalAntiAliasing>, Option<&bevy::camera::Exposure>), With<Camera3d>>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    if let Some(w) = &shots.written {
        if !w.load(Ordering::Relaxed) {
            return;
        }
        shots.written = None;
        if shots.bench > 0 && !shots.times.is_empty() {
            if let Some(mut v) = bench_metrics(&shots.times) {
                if let (Some(obj), Some(s)) = (v.as_object_mut(), shots.list.get(shots.next)) {
                    obj.insert("out".into(), serde_json::json!(s.out));
                }
                shots.views.push(v);
            }
            let cur = std::mem::take(&mut shots.times);
            shots.all_times.extend(cur);
        } else {
            shots.times.clear();
        }
        shots.next += 1;
        shots.settled = 0;
    }
    let Some(shot) = shots.list.get(shots.next).cloned() else {
        if shots.bench > 0 && !shots.bench_written {
            shots.bench_written = true;
            if let Some(ref out_path) = shots.bench_out {
                if let Err(e) = write_bench_out(out_path, &shots.all_times, &shots.views, &stats) {
                    eprintln!("writing {}: {e:#}", out_path.display());
                    if let Ok(mut f) = shots.failures.lock() {
                        f.push(out_path.display().to_string());
                    }
                }
            }
        }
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
        for (mut t, mut p, taa, _) in &mut cams {
            *t = shot.cam.transform(c.top_height);
            *p = shot.cam.projection(shot.fov, c.near, lens.far, c.top_height);
            if let Some(mut taa) = taa {
                taa.reset = true;
            }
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
    let ev = cams.iter().find_map(|(_, _, _, e)| e.map(|e| e.ev100 as f64)).unwrap_or(l.ev100);
    let bench = frame_times(&shots.times, defs.stream.percentile).map(|[mean, median, p, worst]| format!("; frame times (s) mean {mean:.4}, median {median:.4}, at the {} quantile {p:.4}, worst {worst:.4}", defs.stream.percentile)).unwrap_or_default();
    let line = format!("sun {:.1} deg up at {:.0} deg, daylight {:.0} lux, EV100 {:.2}, lamps {}, moon {:.1} deg up, {:.2} lit; {}{bench}", l.elevation, l.azimuth, l.daylight_lux, ev, if l.lamps_on { "on" } else { "off" }, l.moon.elevation, l.moon.lit, stats.line(&defs.stream));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bench_out_writes_structured_timing_json() {
        let dir = std::env::temp_dir().join(format!("hk_bench_out_test_{}", std::process::id()));
        let path = dir.join("bench.json");
        let times = vec![0.008, 0.010, 0.012, 0.010, 0.020];
        let stats = Stats { triangles: 120_000, draws: 18, build_s: 0.42 };
        let views = vec![bench_metrics(&times).unwrap()];
        write_bench_out(&path, &times, &views, &stats).unwrap();
        let val: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(val["frames"].as_u64(), Some(5));
        assert!(val["mean_ms"].as_f64().unwrap() > 11.0);
        assert!((val["median_ms"].as_f64().unwrap() - 10.0).abs() < 1e-6);
        assert!((val["worst_ms"].as_f64().unwrap() - 20.0).abs() < 1e-6);
        assert!(val["p95_ms"].as_f64().unwrap() >= 12.0);
        assert!(val["mean_fps"].as_f64().unwrap() > 80.0);
        assert!(val["p95_fps"].as_f64().unwrap() > 40.0);
        let s = Shots::new(vec![], 10).with_bench_out(Some(path.clone()));
        assert_eq!(s.bench_out, Some(path));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
