use crate::camera::controls::View;
use crate::camera::Mode;
use crate::defs::Defs;
use crate::shots::{PipelinesReady, Target};
use crate::ui::minimap::Plan;
use crate::ui::settings::key_named;
use anyhow::{bail, Context, Result};
use bevy::prelude::{AppExit, ButtonInput, Commands, KeyCode, MessageWriter, MouseButton, On, Real, Res, ResMut, Resource, Time, Vec2};
use bevy::render::view::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured};
use image::{imageops, RgbImage};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};

struct CaptureJob {
    image: bevy::prelude::Image,
    ipc_dir: PathBuf,
    spawn_png: Option<PathBuf>,
    frame_jpg: Option<PathBuf>,
    step: u32,
    elapsed_s: f64,
    budget_s: f64,
    moving: bool,
    active: bool,
    update_live: bool,
    live: Arc<Mutex<LiveState>>,
    encode_pending: Arc<AtomicUsize>,
}

fn spawn_capture_workers(n: usize) -> SyncSender<CaptureJob> {
    let (tx, rx) = mpsc::sync_channel::<CaptureJob>(32);
    let rx = Arc::new(Mutex::new(rx));
    for _ in 0..n {
        let rx = rx.clone();
        std::thread::spawn(move || loop {
            let job = {
                let Ok(guard) = rx.lock() else { break };
                guard.recv()
            };
            let Ok(job) = job else { break };
            if let Ok(dyn_img) = job.image.try_into_dynamic() {
                let rgb = dyn_img.to_rgb8();
                if let Some(ref sp) = job.spawn_png {
                    let _ = rgb.save(sp);
                }
                if let Some(ref fp) = job.frame_jpg {
                    let mut fbuf = Vec::with_capacity(96 * 1024);
                    let mut fenc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut fbuf, 85);
                    if fenc.encode_image(&rgb).is_ok() {
                        let _ = std::fs::write(fp, &fbuf);
                    }
                }
                if job.update_live {
                    let tile_w = 640u32;
                    let tile_h = ((tile_w as f64 * rgb.height() as f64 / rgb.width().max(1) as f64).round() as u32).max(180);
                    let tile = imageops::resize(&rgb, tile_w, tile_h, imageops::FilterType::Triangle);
                    let (jpeg, delta, low_motion) = if let Ok(mut st) = job.live.lock() {
                        let ref_frame = st.step_start_frame.as_ref().or_else(|| st.frames.back());
                        let delta = ref_frame.map(|prev| mean_diff(prev, &tile)).unwrap_or(0.0);
                        st.last_delta = delta;
                        st.low_motion = (job.moving || st.step_had_motion) && delta < 2.0;
                        if st.frames.len() >= 2 {
                            st.frames.pop_front();
                        }
                        st.frames.push_back(tile);
                        (encode_strip(&st.frames), delta, st.low_motion)
                    } else {
                        (vec![], 0.0, false)
                    };
                    if !jpeg.is_empty() {
                        write_bytes_atomic(&job.ipc_dir.join("live.jpg"), &jpeg);
                    }
                    write_status(&job.ipc_dir, job.step, job.elapsed_s, job.budget_s, delta, low_motion, job.active);
                }
            }
            job.encode_pending.fetch_sub(1, Ordering::AcqRel);
        });
    }
    tx
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Press { key: KeyCode, hold: f64 },
    Mode(Mode),
    Shot(PathBuf),
    Quit,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct IpcOp {
    op: String,
    #[serde(default)]
    keys: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    ms: u64,
    #[serde(default)]
    hold: u64,
    #[serde(default)]
    dx: f64,
    #[serde(default)]
    dy: f64,
    #[serde(default)]
    look_dx: f64,
    #[serde(default)]
    look_dy: f64,
    #[serde(default)]
    button: String,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    arm: Option<f64>,
}

#[derive(Clone, Debug, Deserialize)]
struct IpcCmd {
    #[serde(default)]
    saw: String,
    #[serde(default)]
    hold: String,
    #[serde(default)]
    press: String,
    #[serde(default)]
    click: String,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    ms: u64,
    #[serde(default)]
    look_dx: f64,
    #[serde(default)]
    look_dy: f64,
    #[serde(default)]
    items: Vec<IpcOp>,
}

struct ActiveIpc {
    started: f64,
    total_s: f64,
    items: Vec<IpcOp>,
    idx: usize,
    op_started: f64,
    op_entered: bool,
    op_applied_dx: f64,
    op_applied_dy: f64,
    active_keys: Vec<KeyCode>,
    active_btn: Option<MouseButton>,
    mid_captured: bool,
    had_motion_op: bool,
}

#[derive(Default)]
struct LiveState {
    frames: VecDeque<RgbImage>,
    step_start_frame: Option<RgbImage>,
    last_delta: f64,
    low_motion: bool,
    step_had_motion: bool,
}

#[derive(Resource, Default)]
pub struct Script {
    events: Vec<(f64, Event, bool)>,
    held: Vec<(KeyCode, f64)>,
    start: Option<f64>,
    trail: Option<std::fs::File>,
    pending: Arc<AtomicUsize>,
    failures: Arc<Mutex<Vec<String>>>,
    quitting: bool,
    ipc_dir: Option<PathBuf>,
    ipc_budget_s: f64,
    ipc_ready: bool,
    ipc_ready_shot_sent: bool,
    ipc_budget_start: Option<f64>,
    ipc_last_cap: f64,
    ipc_last_live: f64,
    ipc_last_state: f64,
    ipc_step: u32,
    ipc_record_frame: u32,
    ipc_active: Option<ActiveIpc>,
    pub ipc_cursor: Option<Vec2>,
    live: Arc<Mutex<LiveState>>,
    encode_pending: Arc<AtomicUsize>,
    capture_tx: Option<SyncSender<CaptureJob>>,
}

impl Script {
    pub fn waiting_ipc_ready(&self) -> bool {
        self.ipc_dir.is_some() && !self.ipc_ready
    }

    pub fn is_ipc(&self) -> bool {
        self.ipc_dir.is_some()
    }
}

fn all<'a>(args: &'a [String], k: &str) -> Vec<&'a str> {
    args.windows(2).filter(|w| w[0] == k).map(|w| w[1].as_str()).collect()
}

fn parse_ipc_key(name: &str) -> Option<KeyCode> {
    let up = name.trim().to_ascii_uppercase();
    match up.as_str() {
        "W" => Some(KeyCode::KeyW),
        "A" => Some(KeyCode::KeyA),
        "S" => Some(KeyCode::KeyS),
        "D" => Some(KeyCode::KeyD),
        "E" => Some(KeyCode::KeyE),
        "Q" => Some(KeyCode::KeyQ),
        "R" => Some(KeyCode::KeyR),
        "G" => Some(KeyCode::KeyG),
        "V" => Some(KeyCode::KeyV),
        "F" => Some(KeyCode::KeyF),
        "M" => Some(KeyCode::KeyM),
        "C" => Some(KeyCode::KeyC),
        "Z" => Some(KeyCode::KeyZ),
        "X" => Some(KeyCode::KeyX),
        "SHIFT" | "LSHIFT" => Some(KeyCode::ShiftLeft),
        "CTRL" | "LCTRL" => Some(KeyCode::ControlLeft),
        "ALT" | "LALT" => Some(KeyCode::AltLeft),
        "SPACE" => Some(KeyCode::Space),
        "TAB" => Some(KeyCode::Tab),
        "ESC" | "ESCAPE" => Some(KeyCode::Escape),
        "ENTER" | "RETURN" => Some(KeyCode::Enter),
        "F1" => Some(KeyCode::F1),
        "F2" => Some(KeyCode::F2),
        "F5" => Some(KeyCode::F5),
        "F8" => Some(KeyCode::F8),
        "F10" => Some(KeyCode::F10),
        "1" => Some(KeyCode::Digit1),
        "2" => Some(KeyCode::Digit2),
        "3" => Some(KeyCode::Digit3),
        "4" => Some(KeyCode::Digit4),
        "5" => Some(KeyCode::Digit5),
        "6" => Some(KeyCode::Digit6),
        _ => key_named(name),
    }
}

fn write_bytes_atomic(path: &Path, bytes: &[u8]) {
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn write_status(ipc_dir: &Path, step: u32, elapsed_s: f64, budget_s: f64, delta: f64, low_motion: bool, active: bool) {
    let rem = if budget_s > 0.0 { (budget_s - elapsed_s).max(0.0).round() as u64 } else { 9999 };
    let mut line = format!("step={step} elapsed={:.0}s remaining={rem}s delta={delta:.1} active={active}", elapsed_s.max(0.0));
    if low_motion {
        line.push_str(" low_motion=true");
    }
    line.push('\n');
    write_bytes_atomic(&ipc_dir.join("status.txt"), line.as_bytes());
}

fn mean_diff(a: &RgbImage, b: &RgbImage) -> f64 {
    if a.dimensions() != b.dimensions() || a.is_empty() {
        return 0.0;
    }
    let ra = a.as_raw();
    let rb = b.as_raw();
    let mut sum = 0u64;
    let mut n = 0u64;
    for i in (0..ra.len()).step_by(12) {
        sum += ra[i].abs_diff(rb[i]) as u64;
        sum += ra[i + 1].abs_diff(rb[i + 1]) as u64;
        sum += ra[i + 2].abs_diff(rb[i + 2]) as u64;
        n += 3;
    }
    if n == 0 { 0.0 } else { sum as f64 / n as f64 }
}

fn encode_strip(frames: &VecDeque<RgbImage>) -> Vec<u8> {
    let Some(first) = frames.front() else { return vec![] };
    let (tw, th) = first.dimensions();
    let count = frames.len() as u32;
    let mut canvas = RgbImage::new(tw * count, th);
    for (i, f) in frames.iter().enumerate() {
        imageops::replace(&mut canvas, f, (i as u32 * tw) as i64, 0);
    }
    let mut buf = Vec::with_capacity(32 * 1024);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 82);
    let _ = enc.encode_image(&canvas);
    buf
}

fn capture_live(
    ipc_dir: PathBuf,
    spawn_png: Option<PathBuf>,
    frame_jpg: Option<PathBuf>,
    step: u32,
    elapsed_s: f64,
    budget_s: f64,
    moving: bool,
    active: bool,
    update_live: bool,
    target: Option<&Target>,
    live: &Arc<Mutex<LiveState>>,
    pending: &Arc<AtomicUsize>,
    encode_pending: &Arc<AtomicUsize>,
    capture_tx: Option<&SyncSender<CaptureJob>>,
    commands: &mut Commands,
) {
    let pend = pending.clone();
    let enc_pend = encode_pending.clone();
    let live = live.clone();
    let tx = capture_tx.cloned();
    pend.fetch_add(1, Ordering::AcqRel);
    let handler = move |shot: On<ScreenshotCaptured>| {
        let image = shot.image.clone();
        pend.fetch_sub(1, Ordering::AcqRel);
        let Some(ref tx) = tx else { return };
        enc_pend.fetch_add(1, Ordering::AcqRel);
        let job = CaptureJob {
            image,
            ipc_dir: ipc_dir.clone(),
            spawn_png: spawn_png.clone(),
            frame_jpg: frame_jpg.clone(),
            step,
            elapsed_s,
            budget_s,
            moving,
            active,
            update_live,
            live: live.clone(),
            encode_pending: enc_pend.clone(),
        };
        if tx.try_send(job).is_err() {
            enc_pend.fetch_sub(1, Ordering::AcqRel);
        }
    };
    if let Some(t) = target {
        commands.spawn(Screenshot::image(t.0.clone())).observe(handler);
    } else {
        commands.spawn(Screenshot::primary_window()).observe(handler);
    }
}

fn capture_frame(
    out: PathBuf,
    target: Option<&Target>,
    defs: &Defs,
    pending: &Arc<AtomicUsize>,
    failures: &Arc<Mutex<Vec<String>>>,
    commands: &mut Commands,
) {
    if let Some(d) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(d);
    }
    let pend = pending.clone();
    let fails = failures.clone();
    pend.fetch_add(1, Ordering::AcqRel);
    if let Some(t) = target {
        let sd = defs.stream.clone();
        commands.spawn(Screenshot::image(t.0.clone())).observe(move |shot: On<ScreenshotCaptured>| {
            if let Err(e) = crate::shots::write(&shot, &out, &sd) {
                eprintln!("writing {}: {e:#}", out.display());
                if let Ok(mut fl) = fails.lock() {
                    fl.push(out.display().to_string());
                }
            }
            pend.fetch_sub(1, Ordering::AcqRel);
        });
    } else {
        commands.spawn(Screenshot::primary_window()).observe(move |shot: On<ScreenshotCaptured>| {
            let _ = save_to_disk(out.clone());
            if let Ok(img) = shot.image.clone().try_into_dynamic() {
                if let Err(e) = img.to_rgb8().save(&out) {
                    eprintln!("writing {}: {e:#}", out.display());
                    if let Ok(mut fl) = fails.lock() {
                        fl.push(out.display().to_string());
                    }
                }
            }
            pend.fetch_sub(1, Ordering::AcqRel);
        });
    }
}

fn expand_cmd(cmd: &IpcCmd) -> Vec<IpcOp> {
    if !cmd.items.is_empty() {
        return cmd.items.clone();
    }
    let mut ops = Vec::new();
    let ms = if cmd.ms > 0 { cmd.ms.clamp(100, 8000) } else { 3500 };
    if !cmd.hold.trim().is_empty() {
        ops.push(IpcOp {
            op: "hold".into(),
            keys: cmd.hold.clone(),
            key: String::new(),
            ms,
            hold: 0,
            dx: 0.0,
            dy: 0.0,
            look_dx: cmd.look_dx,
            look_dy: cmd.look_dy,
            button: String::new(),
            x: None,
            y: None,
            arm: None,
        });
    } else if cmd.look_dx.abs() > 1e-6 || cmd.look_dy.abs() > 1e-6 {
        ops.push(IpcOp {
            op: "look".into(),
            keys: String::new(),
            key: String::new(),
            ms: 220,
            hold: 0,
            dx: cmd.look_dx,
            dy: cmd.look_dy,
            look_dx: 0.0,
            look_dy: 0.0,
            button: String::new(),
            x: None,
            y: None,
            arm: None,
        });
    }
    if !cmd.press.trim().is_empty() {
        ops.push(IpcOp {
            op: "key".into(),
            keys: String::new(),
            key: cmd.press.clone(),
            ms: 0,
            hold: 90,
            dx: 0.0,
            dy: 0.0,
            look_dx: 0.0,
            look_dy: 0.0,
            button: String::new(),
            x: None,
            y: None,
            arm: None,
        });
    }
    if !cmd.click.trim().is_empty() {
        ops.push(IpcOp {
            op: "click".into(),
            keys: String::new(),
            key: String::new(),
            ms: 0,
            hold: 0,
            dx: 0.0,
            dy: 0.0,
            look_dx: 0.0,
            look_dy: 0.0,
            button: cmd.click.clone(),
            x: cmd.x,
            y: cmd.y,
            arm: None,
        });
    }
    if ops.is_empty() {
        ops.push(IpcOp {
            op: "sleep".into(),
            keys: String::new(),
            key: String::new(),
            ms: cmd.ms.clamp(100, 3000),
            hold: 0,
            dx: 0.0,
            dy: 0.0,
            look_dx: 0.0,
            look_dy: 0.0,
            button: String::new(),
            x: None,
            y: None,
            arm: None,
        });
    }
    ops
}

fn archive_step(ipc_dir: &Path, step: u32) {
    if step == 0 {
        return;
    }
    let live = ipc_dir.join("live.jpg");
    if !live.exists() {
        return;
    }
    if let Some(run_dir) = ipc_dir.parent() {
        let dir = run_dir.join("filmstrips");
        let _ = std::fs::create_dir_all(&dir);
        let dst = dir.join(format!("step_{step:03}.jpg"));
        let _ = std::fs::copy(&live, &dst);
    }
}

fn append_ipc_log(ipc_dir: &Path, step: u32, elapsed_s: f64, saw: &str, items: &[IpcOp], delta: f64, low_motion: bool, rem_s: u64) {
    if let Some(run_dir) = ipc_dir.parent() {
        let path = run_dir.join("playtest_log.jsonl");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let rec = serde_json::json!({
                "step": step,
                "t": (elapsed_s * 100.0).round() / 100.0,
                "saw": saw.trim(),
                "items": items,
                "prev_delta": (delta * 100.0).round() / 100.0,
                "low_motion": low_motion,
                "remaining_s": rem_s,
            });
            let _ = writeln!(f, "{rec}");
        }
    }
}

fn release_active(act: &mut ActiveIpc, keys: &mut ButtonInput<KeyCode>, buttons: &mut ButtonInput<MouseButton>) {
    for kc in act.active_keys.drain(..) {
        keys.release(kc);
    }
    if let Some(mb) = act.active_btn.take() {
        buttons.release(mb);
    }
}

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
    let ipc_dir = all(args, "--ipc").first().map(PathBuf::from);
    if let Some(ref d) = ipc_dir {
        std::fs::create_dir_all(d).with_context(|| format!("creating --ipc {}", d.display()))?;
    }
    let ipc_budget_s = all(args, "--budget").first().map(|b| b.parse::<f64>()).transpose().context("--budget SECS")?.unwrap_or(0.0);
    if events.is_empty() && trail.is_none() && ipc_dir.is_none() {
        return Ok(None);
    }
    let last = events.iter().map(|e| e.0 + if let Event::Press { hold, .. } = e.1 { hold } else { 0.0 }).fold(0.0, f64::max);
    let quit = all(args, "--quit-at").first().map(|q| q.parse::<f64>()).transpose().context("--quit-at SECS")?;
    if ipc_dir.is_none() && (quit.is_some() || !events.is_empty()) {
        events.push((quit.unwrap_or(last + 1.0), Event::Quit, false));
    }
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    let capture_tx = ipc_dir.as_ref().map(|_| spawn_capture_workers(4));
    Ok(Some(Script {
        events,
        held: vec![],
        start: None,
        trail,
        pending: Arc::new(AtomicUsize::new(0)),
        failures: Arc::new(Mutex::new(vec![])),
        quitting: false,
        ipc_dir,
        ipc_budget_s,
        ipc_ready: false,
        ipc_ready_shot_sent: false,
        ipc_budget_start: None,
        ipc_last_cap: -10.0,
        ipc_last_live: -10.0,
        ipc_last_state: -10.0,
        ipc_step: 0,
        ipc_record_frame: 0,
        ipc_active: None,
        ipc_cursor: None,
        live: Arc::new(Mutex::new(LiveState::default())),
        encode_pending: Arc::new(AtomicUsize::new(0)),
        capture_tx,
    }))
}

fn write_state_snapshot(ipc_dir: &Path, play: &mut crate::play::Play, view: &View) {
    let nav_goal: Option<[f64; 2]> = std::fs::read_to_string(ipc_dir.join("nav_goal.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let mut payload = play.state_snapshot(view.cam.yaw, view.cam.pitch, nav_goal, crate::play::actions::gaze_dir(view));
    payload["boom"] = serde_json::json!([view.boom.arm, view.boom.yaw, view.boom.pitch, view.threat_k, view.boom.lift]);
    write_bytes_atomic(&ipc_dir.join("state.json"), payload.to_string().as_bytes());
    write_bytes_atomic(&ipc_dir.join("metrics.json"), play.progress_metrics().to_string().as_bytes());
}

#[allow(clippy::too_many_arguments)]
fn step_ipc(
    t: f64,
    defs: &Defs,
    target: Option<&Target>,
    ready: Option<&PipelinesReady>,
    plan: Option<&Plan>,
    s: &mut Script,
    keys: &mut ButtonInput<KeyCode>,
    buttons: &mut ButtonInput<MouseButton>,
    view: &mut View,
    zoom: Option<&mut crate::camera::zoom::Zoom>,
    play: Option<&mut crate::play::Play>,
    vp: Vec2,
    commands: &mut Commands,
    exit: &mut MessageWriter<AppExit>,
) {
    let Some(ipc_dir) = s.ipc_dir.clone() else { return };
    if !s.ipc_ready {
        let pipelines_ok = ready.is_none_or(|r| r.0.load(Ordering::Relaxed));
        let minimap_ok = plan.is_none_or(|p| p.frames > defs.window.settle_frames);
        if !pipelines_ok || !minimap_ok {
            return;
        }
        if !s.ipc_ready_shot_sent {
            s.ipc_ready_shot_sent = true;
            s.ipc_last_cap = t;
            s.ipc_last_live = t;
            capture_live(ipc_dir.clone(), Some(ipc_dir.join("spawn.png")), None, 0, 0.0, s.ipc_budget_s, false, false, true, target, &s.live, &s.pending, &s.encode_pending, s.capture_tx.as_ref(), commands);
            return;
        }
        if s.pending.load(Ordering::Acquire) == 0 {
            s.ipc_ready = true;
            write_bytes_atomic(&ipc_dir.join("ready.json"), b"{\"ready\":true}");
        }
        return;
    }

    let elapsed_s = s.ipc_budget_start.map(|st| (t - st).max(0.0)).unwrap_or(0.0);
    if s.ipc_budget_s > 0.0 && s.ipc_budget_start.is_some() && elapsed_s >= s.ipc_budget_s {
        if let Some(mut act) = s.ipc_active.take() {
            release_active(&mut act, keys, buttons);
        }
        archive_step(&ipc_dir, s.ipc_step);
        if let Some(p) = play {
            write_bytes_atomic(&ipc_dir.join("metrics.json"), p.progress_metrics().to_string().as_bytes());
        }
        let (delta, low_motion) = s.live.lock().map(|l| (l.last_delta, l.low_motion)).unwrap_or((0.0, false));
        write_status(&ipc_dir, s.ipc_step, elapsed_s, s.ipc_budget_s, delta, low_motion, false);
        s.quitting = true;
        return;
    }

    let cmd_path = ipc_dir.join("cmd.json");
    if cmd_path.exists() {
        if let Ok(raw) = std::fs::read_to_string(&cmd_path) {
            if let Ok(cmd) = serde_json::from_str::<IpcCmd>(&raw) {
                let _ = std::fs::remove_file(&cmd_path);
                if let Some(mut prev) = s.ipc_active.take() {
                    release_active(&mut prev, keys, buttons);
                }
                archive_step(&ipc_dir, s.ipc_step);
                let items = expand_cmd(&cmd);
                let total_s: f64 = items
                    .iter()
                    .map(|op| match op.op.as_str() {
                        "hold" | "look" | "sleep" => (op.ms.max(40) as f64) / 1000.0,
                        "key" => (op.hold.max(80) as f64) / 1000.0,
                        "click" => 0.12,
                        _ => 0.0,
                    })
                    .sum();
                let had_motion_op = items.iter().any(|op| matches!(op.op.as_str(), "hold" | "look"));
                if s.ipc_budget_start.is_none() {
                    s.ipc_budget_start = Some(t);
                }
                let cur_elapsed = s.ipc_budget_start.map(|st| (t - st).max(0.0)).unwrap_or(0.0);
                s.ipc_step += 1;
                let (delta, low_motion) = if let Ok(mut st) = s.live.lock() {
                    let prev = (st.last_delta, st.low_motion);
                    st.step_start_frame = st.frames.back().cloned();
                    st.step_had_motion = had_motion_op;
                    prev
                } else {
                    (0.0, false)
                };
                let rem_s = if s.ipc_budget_s > 0.0 { (s.ipc_budget_s - cur_elapsed).max(0.0).round() as u64 } else { 9999 };
                append_ipc_log(&ipc_dir, s.ipc_step, cur_elapsed, &cmd.saw, &items, delta, low_motion, rem_s);
                if let Some(ref p) = play {
                    write_bytes_atomic(&ipc_dir.join("metrics.json"), p.progress_metrics().to_string().as_bytes());
                }
                s.ipc_active = Some(ActiveIpc {
                    started: t,
                    total_s,
                    items,
                    idx: 0,
                    op_started: t,
                    op_entered: false,
                    op_applied_dx: 0.0,
                    op_applied_dy: 0.0,
                    active_keys: Vec::new(),
                    active_btn: None,
                    mid_captured: false,
                    had_motion_op,
                });
            }
        }
    }

    let mut want_cap = false;
    let mut moving_now = false;
    if let Some(mut act) = s.ipc_active.take() {
        moving_now = act.had_motion_op;
        let act_elapsed = t - act.started;
        if !act.mid_captured && act.total_s >= 0.4 && act.total_s <= 1.5 && act_elapsed >= act.total_s * 0.5 {
            act.mid_captured = true;
            want_cap = true;
        }
        if act.idx < act.items.len() {
            let op = act.items[act.idx].clone();
            let dur_s = match op.op.as_str() {
                "hold" | "look" | "sleep" => (op.ms.max(40) as f64) / 1000.0,
                "key" => (op.hold.max(80) as f64) / 1000.0,
                "click" => 0.12,
                _ => 0.0,
            };
            if !act.op_entered {
                act.op_entered = true;
                act.op_started = t;
                match op.op.as_str() {
                    "hold" => {
                        for kname in op.keys.split([',', '+']) {
                            let trim = kname.trim();
                            if trim.eq_ignore_ascii_case("RMB") {
                                buttons.press(MouseButton::Right);
                                act.active_btn = Some(MouseButton::Right);
                            } else if trim.eq_ignore_ascii_case("LMB") {
                                buttons.press(MouseButton::Left);
                                act.active_btn = Some(MouseButton::Left);
                            } else if let Some(kc) = parse_ipc_key(trim) {
                                keys.press(kc);
                                act.active_keys.push(kc);
                            }
                        }
                    }
                    "key" => {
                        if let Some(kc) = parse_ipc_key(&op.key) {
                            keys.press(kc);
                            act.active_keys.push(kc);
                        }
                    }
                    "click" => {
                        if let (Some(nx), Some(ny)) = (op.x, op.y) {
                            s.ipc_cursor = Some(Vec2::new((nx.clamp(0.0, 1.0) as f32) * vp.x, (ny.clamp(0.0, 1.0) as f32) * vp.y));
                        }
                        let mb = if op.button == "right" { MouseButton::Right } else { MouseButton::Left };
                        buttons.press(mb);
                        act.active_btn = Some(mb);
                    }
                    "zoom" => {
                        if let (Some(z), Some(arm)) = (zoom, op.arm) {
                            let [lo, hi] = crate::camera::zoom::third_range(defs.camera.follow);
                            let k = (1.0 / arm.max(0.1)).clamp(lo, hi);
                            z.target = k;
                        }
                    }
                    "quit" => {
                        release_active(&mut act, keys, buttons);
                        archive_step(&ipc_dir, s.ipc_step);
                        s.quitting = true;
                        exit.write(AppExit::Success);
                        return;
                    }
                    _ => {}
                }
            }
            let frac = if dur_s > 0.0 { ((t - act.op_started) / dur_s).clamp(0.0, 1.0) } else { 1.0 };
            let (target_dx, target_dy) = match op.op.as_str() {
                "look" => (op.dx, op.dy),
                "hold" => (op.look_dx, op.look_dy),
                _ => (0.0, 0.0),
            };
            let ddx = target_dx * frac - act.op_applied_dx;
            let ddy = target_dy * frac - act.op_applied_dy;
            if ddx.abs() > 1e-6 || ddy.abs() > 1e-6 {
                view.cam.yaw = (view.cam.yaw + ddx * defs.controls.look).rem_euclid(360.0);
                view.cam.pitch = (view.cam.pitch - ddy * defs.controls.look).clamp(-defs.controls.max_pitch, defs.controls.max_pitch);
                act.op_applied_dx += ddx;
                act.op_applied_dy += ddy;
            }
            if t - act.op_started >= dur_s {
                release_active(&mut act, keys, buttons);
                s.ipc_cursor = None;
                act.idx += 1;
                act.op_started = t;
                act.op_entered = false;
                act.op_applied_dx = 0.0;
                act.op_applied_dy = 0.0;
            }
            if act.idx < act.items.len() {
                s.ipc_active = Some(act);
            } else {
                want_cap = true;
            }
        }
    }

    let frames_dir = ipc_dir.join("frames");
    let recording = frames_dir.is_dir();
    if t - s.ipc_last_state >= 0.10 || want_cap {
        if let Some(p) = play {
            s.ipc_last_state = t;
            write_state_snapshot(&ipc_dir, p, view);
        }
    }
    let periodic = t - s.ipc_last_cap >= if recording { 1.0 / 30.0 } else { 1.0 };
    let update_live = want_cap || (t - s.ipc_last_live >= if recording { 1.0 } else { 0.4 });
    if (want_cap || periodic) && s.pending.load(Ordering::Acquire) < 8 && s.encode_pending.load(Ordering::Acquire) < 24 {
        s.ipc_last_cap = t;
        if update_live {
            s.ipc_last_live = t;
        }
        let frame_jpg = if recording {
            s.ipc_record_frame += 1;
            let name = format!("f_{:06}.jpg", s.ipc_record_frame);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(frames_dir.join("timestamps.txt")) {
                let _ = writeln!(f, "{name} {:.6}", t);
            }
            Some(frames_dir.join(name))
        } else {
            None
        };
        capture_live(ipc_dir, None, frame_jpg, s.ipc_step, elapsed_s, s.ipc_budget_s, moving_now, s.ipc_active.is_some(), update_live, target, &s.live, &s.pending, &s.encode_pending, s.capture_tx.as_ref(), commands);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    time: Res<Time<Real>>,
    defs: Res<Defs>,
    target: Option<Res<Target>>,
    ready: Option<Res<PipelinesReady>>,
    plan: Option<Res<Plan>>,
    mut s: ResMut<Script>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut view: ResMut<View>,
    mut zoom: Option<ResMut<crate::camera::zoom::Zoom>>,
    mut play: Option<ResMut<crate::play::Play>>,
    viewport: Option<Res<crate::ui::ViewportSize>>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    if s.quitting {
        if s.pending.load(Ordering::Acquire) == 0 && s.encode_pending.load(Ordering::Acquire) == 0 {
            let failed = !s.failures.lock().map(|f| f.is_empty()).unwrap_or(false);
            exit.write(if failed { AppExit::error() } else { AppExit::Success });
        }
        return;
    }
    if s.ipc_dir.is_some() {
        let now = time.elapsed_secs_f64();
        let t = now - *s.start.get_or_insert(now);
        let vp = viewport.as_deref().map_or(Vec2::new(1280.0, 720.0), |v| v.0);
        step_ipc(t, &defs, target.as_deref(), ready.as_deref(), plan.as_deref(), &mut s, &mut keys, &mut buttons, &mut view, zoom.as_deref_mut(), play.as_deref_mut(), vp, &mut commands, &mut exit);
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
        if *at > t || shot_this_frame {
            break;
        }
        let pipelines_ok = ready.as_deref().is_none_or(|r| r.0.load(Ordering::Relaxed));
        if matches!(e, Event::Shot(_)) && target.is_some() && (pending.load(Ordering::Acquire) > 0 || !pipelines_ok) {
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
                capture_frame(f.clone(), target.as_deref(), &defs, &pending, &failures, &mut commands);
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
