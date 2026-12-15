//! Video capture (VIS-170): the record key starts and stops it. While on, the window is saved as a
//! numbered frame at the video's rate (by the real clock: a slow frame repeats no frame and drops
//! none it did not draw) into a folder of its own under the captures; when stopped, the frames are
//! encoded to an H.264 MP4 beside them by `ffmpeg` where it is installed (else the frames stay,
//! and the notice says so). Values in defs/render/window.toml [video].

use super::marks::MapDir;
use super::settings::Settings;
use super::hud::Notice;
use crate::defs::Defs;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use std::path::{Path, PathBuf};

#[derive(Resource, Default)]
pub struct Recording {
    dir: Option<PathBuf>,
    last_due: u64,
    saved: u64,
    start: f64,
}

impl Recording {
    pub fn elapsed(&self, now: f64) -> Option<f64> {
        self.dir.as_ref().map(|_| (now - self.start).max(0.0))
    }
}

/// next free `video-N` slot (neither folder nor encoded MP4 exists yet)
pub fn next_video(dir: &Path) -> usize {
    (1..).find(|n| !dir.join(format!("video-{n}")).exists() && !dir.join(format!("video-{n}.mp4")).exists()).unwrap_or(1)
}

#[allow(clippy::too_many_arguments)]
pub fn keys(keys: Res<ButtonInput<KeyCode>>, settings: Res<Settings>, help: Option<Res<super::hud::Help>>, defs: Res<Defs>, dir: Res<MapDir>, time: Res<Time<Real>>, mut rec: ResMut<Recording>, mut notice: ResMut<Notice>, mut sound: MessageWriter<crate::audio::Play>, mut commands: Commands) {
    let now = time.elapsed_secs_f64();
    let until = now + defs.ui.notice_s;
    if !super::modal_open(&settings, help.as_deref()) && settings.keys.get("record").is_some_and(|k| keys.just_pressed(*k)) {
        match rec.dir.take() {
            None => {
                let out = dir.0.join(&defs.window.captures);
                let n = next_video(&out);
                let d = out.join(format!("video-{n}"));
                if let Err(e) = std::fs::create_dir_all(&d) {
                    *notice = Notice { text: format!("cannot make {}: {e}", d.display()), until };
                    return;
                }
                *notice = Notice { text: format!("Recording to {}", d.file_name().map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into_owned())), until };
                *rec = Recording { dir: Some(d), last_due: 0, saved: 0, start: now };
                sound.write(crate::audio::Play::ui("ui_open"));
            }
            Some(d) => {
                *notice = Notice { text: encode(&d, &defs.window.video), until };
                sound.write(crate::audio::Play::ui("ui_close"));
                return;
            }
        }
    }
    let Some(d) = rec.dir.clone() else { return };
    // pace captures by real clock, but number saved frames contiguously so slow frames never create gaps that stop ffmpeg
    let due = ((now - rec.start) * defs.window.video.fps).floor() as u64 + 1;
    if rec.last_due < due {
        rec.last_due = due;
        rec.saved += 1;
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(d.join(format!("frame-{:06}.png", rec.saved))));
    }
}

/// the frames as an MP4 by ffmpeg, in the background; what became of them
fn encode(d: &std::path::Path, v: &crate::defs::Video) -> String {
    let out = d.with_extension("mp4");
    let args: Vec<String> = vec!["-y".into(), "-loglevel".into(), "error".into(), "-framerate".into(), format!("{}", v.fps), "-start_number".into(), "1".into(), "-i".into(), d.join("frame-%06d.png").to_string_lossy().into(), "-c:v".into(), v.codec.clone(), "-pix_fmt".into(), "yuv420p".into(), "-crf".into(), v.crf.to_string(), out.to_string_lossy().into()];
    match std::process::Command::new(&v.encoder).args(&args).spawn() {
        Ok(_) => format!("encoding {}", out.display()),
        Err(e) => format!("frames kept in {} ({} not run: {e})", d.display(), v.encoder),
    }
}
