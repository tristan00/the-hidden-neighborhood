//! A scripted window run (SRC182, VIS-157): keys pressed at set times on the script's clock (the
//! seconds since the first frame), the camera put in a mode at set times, screenshots taken at set
//! times, the camera's trail written as CSV each frame, and the window closed after the last event.
//! The same window, input and interface as a person's run: the script only presses keys.
//!
//! mapview <map> --press SECS:KEY[:HOLD] ... --cam-at SECS:walk|third|fly ... --shot FILE@SECS ...
//! [--trail FILE.csv] [--quit-at SECS]

use crate::camera::controls::View;
use crate::camera::Mode;
use crate::ui::settings::key_named;
use anyhow::{bail, Context, Result};
use bevy::prelude::{AppExit, ButtonInput, Commands, KeyCode, MessageWriter, Real, Res, ResMut, Resource, Time};
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use std::io::Write;
use std::path::PathBuf;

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
    Ok(Some(Script { events, held: vec![], start: None, trail }))
}

/// the script's events due this frame, run before the camera and the interface read the keys
pub fn run(time: Res<Time<Real>>, mut s: ResMut<Script>, mut keys: ResMut<ButtonInput<KeyCode>>, mut view: ResMut<View>, mut commands: Commands, mut exit: MessageWriter<AppExit>) {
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
    for (at, e, done) in s.events.iter_mut().filter(|e| !e.2) {
        if *at > t {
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
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(f.clone()));
            }
            Event::Quit => {
                exit.write(AppExit::Success);
            }
        }
    }
    s.held.extend(pressed);
    if let Some(f) = s.trail.as_mut() {
        let c = &view.cam;
        let _ = writeln!(f, "{t:.3},{:.3},{:.3},{:.3},{:.2},{:.2},{:?}", c.x, c.y, c.z, c.yaw, c.pitch, view.mode);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_makes_the_events() {
        let a: Vec<String> = ["map", "--press", "1.5:KeyW:2", "--cam-at", "4:fly", "--shot", "a.png@3", "--shot", "b.png"].iter().map(|s| s.to_string()).collect();
        let s = parse(&a).unwrap().unwrap();
        let ev: Vec<(f64, Event)> = s.events.into_iter().map(|e| (e.0, e.1)).collect();
        assert_eq!(ev[0], (1.5, Event::Press { key: KeyCode::KeyW, hold: 2.0 }));
        assert_eq!(ev[1], (3.0, Event::Shot(PathBuf::from("a.png"))));
        assert_eq!(ev[2], (4.0, Event::Mode(Mode::Fly)));
        assert_eq!(ev[3], (5.0, Event::Quit));
        assert!(parse(&["map".to_string()]).unwrap().is_none());
    }
}
