//! A scripted window run (SRC182, VIS-157): keys pressed at set times on the script's clock (the
//! seconds since the first frame), the camera put in a mode at set times, screenshots taken at set
//! times, the camera's trail written as CSV each frame, and the window closed after the last event.
//! The same window, input and interface as a person's run: the script only presses keys.
//!
//! mapview <map> --press SECS:KEY[:HOLD] ... --cam-at SECS:walk|third|fly ... --shot FILE@SECS ...
//! [--trail FILE.csv] [--quit-at SECS]

use crate::camera::controls::View;
use crate::camera::Mode;
use crate::defs::Defs;
use crate::shots::{PipelinesReady, Target};
use crate::ui::minimap::Plan;
use crate::ui::settings::key_named;
use anyhow::{bail, Context, Result};
use bevy::prelude::{AppExit, ButtonInput, Commands, KeyCode, MessageWriter, On, Real, Res, ResMut, Resource, Time};
use bevy::render::view::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// one scripted event, at `at` seconds on the script's clock
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Press { key: KeyCode, hold: f64 },
    Mode(Mode),
    Shot(PathBuf),
    Quit,
}

#[derive(Resource, Default)]
pub struct Script {
    /// (at, event, done)
    events: Vec<(f64, Event, bool)>,
    /// keys held, and when each is let go
    held: Vec<(KeyCode, f64)>,
    start: Option<f64>,
    trail: Option<std::fs::File>,
    /// in-flight headless screenshots (Quit waits until every shot has finished writing)
    pending: Arc<AtomicUsize>,
    failures: Arc<Mutex<Vec<String>>>,
    quitting: bool,
}

/// every value of a repeated option
fn all<'a>(args: &'a [String], k: &str) -> Vec<&'a str> {
    args.windows(2).filter(|w| w[0] == k).map(|w| w[1].as_str()).collect()
}

/// the script the command line gives, if any (the options above; a --shot value without @SECS is
/// the offline frame of shots/args.rs, not a scripted one)
pub fn parse(args: &[String]) -> Result<Option<Script>> {
    let mut events = vec![];
    for p in all(args, "--press") {
        let mut it = p.split(':');
        let (Some(at), Some(key)) = (it.next(), it.next()) else { bail!("--press is SECS:KEY[:HOLD], not {p}") };
        let key = key_named(key).with_context(|| format!("--press {p}: no key {key} (engine key names: KeyW, Space, F10)"))?;
        let hold = it.next().map(str::parse).transpose().with_context(|| format!("--press {p}: hold"))?.unwrap_or(0.0);
        events.push((at.parse::<f64>().with_context(|| format!("--press {p}"))?, Event::Press { key, hold }, false));
    }
    for p in all(args, "--cam-at") {
        let (at, m) = p.split_once(':').with_context(|| format!("--cam-at is SECS:MODE, not {p}"))?;
        let mode = match m {
            "walk" => Mode::Walk,
            "third" => Mode::Third,
            "fly" => Mode::Fly,
            x => bail!("--cam-at {p}: mode walk, third or fly, not {x}"),
        };
        events.push((at.parse()?, Event::Mode(mode), false));
    }
    for s in all(args, "--shot").into_iter().filter(|s| s.contains('@')) {
        let (file, at) = s.rsplit_once('@').context("--shot FILE@SECS")?;
        events.push((at.parse().with_context(|| format!("--shot {s}"))?, Event::Shot(PathBuf::from(file)), false));
    }
    let trail = all(args, "--trail").first().map(|f| -> Result<std::fs::File> {
        let mut f = std::fs::File::create(f).with_context(|| format!("--trail {f}"))?;
        writeln!(f, "t,x,y,z,yaw,pitch,mode")?;
        Ok(f)
    });
    let trail = trail.transpose()?;
    if events.is_empty() && trail.is_none() {
        return Ok(None);
    }
    // the window closes after the last event, or when told
    let last = events.iter().map(|e| e.0 + if let Event::Press { hold, .. } = e.1 { hold } else { 0.0 }).fold(0.0, f64::max);
    let quit = all(args, "--quit-at").first().map(|q| q.parse::<f64>()).transpose().context("--quit-at SECS")?;
    if quit.is_some() || !events.is_empty() {
        events.push((quit.unwrap_or(last + 1.0), Event::Quit, false));
    }
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(Some(Script { events, held: vec![], start: None, trail, pending: Arc::new(AtomicUsize::new(0)), failures: Arc::new(Mutex::new(vec![])), quitting: false }))
}

/// the script's events due this frame, run before the camera and the interface read the keys
#[allow(clippy::too_many_arguments)]
pub fn run(
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    target: Option<Res<Target>>,
    ready: Option<Res<PipelinesReady>>,
    plan: Option<Res<Plan>>,
    mut s: ResMut<Script>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut view: ResMut<View>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    if s.quitting {
        if s.pending.load(Ordering::Acquire) == 0 {
            let failed = !s.failures.lock().map(|f| f.is_empty()).unwrap_or(false);
            exit.write(if failed { AppExit::error() } else { AppExit::Success });
        }
        return;
    }
    if target.is_some() && s.start.is_none() {
        let pipelines_ok = ready.as_deref().is_none_or(|r| r.0.load(Ordering::Relaxed));
        let minimap_ok = plan.is_none_or(|p| p.frames > defs.window.settle_frames);
        if !pipelines_ok || !minimap_ok {
            return;
        }
    }
    let now = time.elapsed_secs_f64();
    let t = now - *s.start.get_or_insert(now);
    let mut still = vec![];
    for (k, until) in std::mem::take(&mut s.held) {
        if t >= until {
            keys.release(k);
        } else {
            still.push((k, until));
        }
    }
    s.held = still;
    let mut pressed = vec![];
    let mut quit_later = false;
    let pending = s.pending.clone();
    let failures = s.failures.clone();
    let mut shot_this_frame = false;
    for (at, e, done) in s.events.iter_mut().filter(|e| !e.2) {
        if *at > t {
            break;
        }
        // Bevy drops duplicate Screenshot requests targeting the same image in one frame, and
        // switching projections (e.g. KeyT top view) compiles specialized pipelines asynchronously
        let pipelines_ok = ready.as_deref().is_none_or(|r| r.0.load(Ordering::Relaxed));
        if matches!(e, Event::Shot(_)) && target.is_some() && (shot_this_frame || pending.load(Ordering::Acquire) > 0 || !pipelines_ok) {
            break;
        }
        *done = true;
        match e {
            Event::Press { key, hold } => {
                keys.press(*key);
                pressed.push((*key, *at + hold.max(0.0)));
            }
            Event::Mode(m) => view.mode = *m,
            Event::Shot(f) => {
                shot_this_frame = true;
                if let Some(t) = target.as_deref() {
                    let out = f.clone();
                    let sd = defs.stream.clone();
                    let pend = pending.clone();
                    let fails = failures.clone();
                    pend.fetch_add(1, Ordering::AcqRel);
                    commands.spawn(Screenshot::image(t.0.clone())).observe(move |shot: On<ScreenshotCaptured>| {
                        match crate::shots::write(&shot, &out, &sd) {
                            Ok(clip) => println!("{}: scripted headless shot; clipped pixels {clip:.4}", out.display()),
                            Err(e) => {
                                eprintln!("writing {}: {e:#}", out.display());
                                if let Ok(mut fl) = fails.lock() {
                                    fl.push(out.display().to_string());
                                }
                            }
                        }
                        pend.fetch_sub(1, Ordering::AcqRel);
                    });
                } else {
                    if let Some(d) = f.parent().filter(|d| !d.as_os_str().is_empty()) {
                        let _ = std::fs::create_dir_all(d);
                    }
                    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(f.clone()));
                }
            }
            Event::Quit => {
                if pending.load(Ordering::Acquire) == 0 {
                    let failed = !failures.lock().map(|f| f.is_empty()).unwrap_or(false);
                    exit.write(if failed { AppExit::error() } else { AppExit::Success });
                } else {
                    quit_later = true;
                }
            }
        }
    }
    if quit_later {
        s.quitting = true;
    }
    s.held.extend(pressed);
    if let Some(f) = s.trail.as_mut() {
        let c = &view.cam;
        let _ = writeln!(f, "{t:.3},{:.3},{:.3},{:.3},{:.2},{:.2},{:?}", c.x, c.y, c.z, c.yaw, c.pitch, view.mode);
    }
}
