use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Capturing, Screenshot, ScreenshotCaptured};

use crate::prefs::{Act, Binds};
use crate::ui::style::{text, SMALL_SIZE};

const NOTICE_S: f32 = 2.5;
const FRAME: Duration = Duration::from_nanos(33_333_333);
const QUEUE: usize = 8;

pub struct CapturePlugin;

impl Plugin for CapturePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Notice>()
            .init_resource::<Recorder>()
            .add_systems(Startup, spawn_toast)
            .add_systems(Update, (screenshot, toggle_video, show_notice))
            .add_systems(Last, film);
    }
}

#[derive(Resource, Default)]
pub struct Notice(pub String);

#[derive(Component)]
struct Toast;

fn spawn_toast(mut commands: Commands) {
    commands.spawn((
        Toast,
        crate::screen::Persistent,
        Node { position_type: PositionType::Absolute, top: Val::Px(12.0), left: Val::Percent(30.0), max_width: Val::Percent(60.0), padding: UiRect::all(Val::Px(8.0)), ..default() },
        BackgroundColor(Color::srgba(0.05, 0.08, 0.12, 0.85)),
        Visibility::Hidden,
        GlobalZIndex(110),
        Text::new(""),
        text(SMALL_SIZE, Color::WHITE),
    ));
}

fn show_notice(time: Res<Time<Real>>, notice: Res<Notice>, mut until: Local<f32>, toast: Single<(&mut Text, &mut Visibility), With<Toast>>) {
    let (mut shown, mut visible) = toast.into_inner();
    if notice.is_changed() && !notice.is_added() {
        shown.0.clone_from(&notice.0);
        *until = time.elapsed_secs() + NOTICE_S;
    }
    visible.set_if_neq(if time.elapsed_secs() < *until { Visibility::Inherited } else { Visibility::Hidden });
}

fn new_file(kind: &str, extension: &str) -> Result<PathBuf, String> {
    let dir = area::data_dir().join("captures");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    Ok(dir.join(format!("{kind}-{ms}.{extension}")))
}

fn screenshot(binds: Binds, mut commands: Commands, mut notice: ResMut<Notice>) {
    if !binds.just_pressed(Act::Screenshot) {
        return;
    }
    match new_file("screenshot", "png") {
        Ok(path) => {
            let mut save = save_to_disk(path.clone());
            commands.spawn(Screenshot::primary_window()).observe(move |shot: On<ScreenshotCaptured>, mut notice: ResMut<Notice>| {
                save(shot);
                notice.0 = if path.exists() { format!("Saved {}", path.display()) } else { format!("Cannot save {}", path.display()) };
            });
        }
        Err(e) => notice.0 = format!("Screenshot: {e}"),
    }
}

type Frame = (Duration, Image);

struct Video {
    frames: SyncSender<Option<Frame>>,
    writer: JoinHandle<Result<(), String>>,
    path: PathBuf,
    started: Instant,
    next: Duration,
    stopping: bool,
}

impl Video {
    fn stop(&mut self) {
        if !std::mem::replace(&mut self.stopping, true) {
            let _ = self.frames.send(None);
        }
    }

    fn outcome(self) -> String {
        match self.writer.join() {
            Ok(Ok(())) => format!("Saved {}", self.path.display()),
            Ok(Err(e)) => format!("Video: {e}"),
            Err(_) => "Video: the writer crashed".into(),
        }
    }
}

#[derive(Resource, Default)]
struct Recorder(Option<Video>);

fn toggle_video(binds: Binds, mut recorder: ResMut<Recorder>, mut notice: ResMut<Notice>) {
    if let Some(done) = recorder.0.take_if(|v| v.writer.is_finished()) {
        notice.0 = done.outcome();
    }
    if !binds.just_pressed(Act::Video) {
        return;
    }
    if let Some(v) = &mut recorder.0 {
        v.stop();
        return;
    }
    match new_file("video", "mp4") {
        Ok(path) => {
            let (frames, queue) = sync_channel(QUEUE);
            let file = path.clone();
            let writer = std::thread::spawn(move || write(&file, &queue));
            recorder.0 = Some(Video { frames, writer, path, started: Instant::now(), next: Duration::ZERO, stopping: false });
            notice.0 = format!("Recording, {} stops", binds.prefs.bind(Act::Video).label());
        }
        Err(e) => notice.0 = format!("Video: {e}"),
    }
}

fn film(mut recorder: ResMut<Recorder>, mut exits: MessageReader<AppExit>, queued: Query<(), (With<Screenshot>, Without<Capturing>)>, mut commands: Commands) {
    if exits.read().next().is_some() {
        if let Some(mut v) = recorder.0.take() {
            v.stop();
            println!("capture: {}", v.outcome());
        }
        return;
    }
    let Some(v) = recorder.0.as_mut().filter(|v| !v.stopping) else { return };
    let at = v.started.elapsed();
    if at < v.next || !queued.is_empty() {
        return;
    }
    v.next = (v.next + FRAME).max(at);
    let frames = v.frames.clone();
    commands.spawn(Screenshot::primary_window()).observe(move |shot: On<ScreenshotCaptured>| {
        let _ = frames.try_send(Some((at, shot.image.clone())));
    });
}

#[cfg(windows)]
fn write(path: &Path, queue: &Receiver<Option<Frame>>) -> Result<(), String> {
    let mut film: Option<(crate::mp4::Writer, UVec2, Duration)> = None;
    while let Ok(Some((at, image))) = queue.recv() {
        let size = image.size() / 2 * 2;
        let image = image.try_into_dynamic().map_err(|e| e.to_string())?.into_rgba8();
        let (writer, first, last) = match &mut film {
            Some(f) => f,
            none => none.insert((crate::mp4::Writer::new(path, size.x, size.y)?, size, Duration::ZERO)),
        };
        if *first != size {
            eprintln!("capture: the window changed size, so the video ends here");
            break;
        }
        if at > *last || last.is_zero() {
            writer.frame(at, &image)?;
            *last = at;
        }
    }
    film.ok_or("no frames were captured")?.0.finish()
}

#[cfg(not(windows))]
fn write(_: &Path, _: &Receiver<Option<Frame>>) -> Result<(), String> {
    Err("recording needs Windows".into())
}
