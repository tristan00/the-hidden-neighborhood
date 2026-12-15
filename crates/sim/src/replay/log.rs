//! The action log: the run's spec, the map and game files it was made from (by hash), every command
//! with its tick, and the state hash every so often. A log is a save: loading replays it and checks
//! every hash on the way, so a save from another build or another map is refused, not misread.

use super::def;
use super::hash::of_bytes;
use crate::act::Command;
use crate::world::{Sim, Spec};
use anyhow::{bail, Context, Result};
use map::game::GameLayer;
use map::schema::Map;
use std::sync::Arc;

const HEADER: &str = "# sim log v1";

/// a save slot's file extension
pub const SAVE_EXT: &str = "simlog";

/// a run that writes its log as it goes
pub struct Recorder {
    pub sim: Sim,
    pub lines: Vec<String>,
}

impl Recorder {
    /// start a run from the map and game files' text
    pub fn new(map_json: &str, game_json: &str, spec: Spec) -> Result<Recorder> {
        let map: Map = serde_json::from_str(map_json).context("map.json")?;
        let layer: GameLayer = serde_json::from_str(game_json).context("game.json")?;
        Recorder::of(map, layer, files(map_json, game_json), spec)
    }

    /// start a run from the map and game layer already read, `files` naming their files' bytes
    /// (`files`)
    pub fn of(map: impl Into<Arc<Map>>, layer: impl Into<Arc<GameLayer>>, files: String, spec: Spec) -> Result<Recorder> {
        let lines = vec![HEADER.to_string(), format!("spec {}", serde_json::to_string(&spec)?), format!("files {files}")];
        Ok(Recorder { sim: Sim::new(map, layer, spec)?, lines })
    }

    pub fn step(&mut self, cmds: &[Command]) {
        for c in cmds {
            self.lines.push(format!("{} {}", self.sim.clock.tick, c.text()));
        }
        self.sim.step(cmds);
        if self.sim.clock.tick % def().hash_every == 0 {
            self.lines.push(format!("= {} {:016x}", self.sim.clock.tick, self.sim.hash()));
        }
    }

    pub fn text(&self) -> String {
        let mut t = self.lines.join("\n");
        t.push_str(&format!("\nend {}\n", self.sim.clock.tick));
        t
    }

    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        std::fs::write(path, self.text()).with_context(|| format!("writing {}", path.display()))
    }
}

/// the save slot `name` in a saves folder: one log file a slot
pub fn slot(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    dir.join(format!("{name}.{SAVE_EXT}"))
}

/// the saves in a folder: (slot name, path, last written), newest first
pub fn slots(dir: &std::path::Path) -> Result<Vec<(String, std::path::PathBuf, std::time::SystemTime)>> {
    let mut v = vec![];
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(v) };
    for e in rd {
        let p = e?.path();
        if p.extension().is_some_and(|x| x == SAVE_EXT) {
            let name = p.file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
            let when = std::fs::metadata(&p)?.modified()?;
            v.push((name, p, when));
        }
    }
    v.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    Ok(v)
}

/// the map and game files a log was made from, by the hashes of their bytes
pub fn files(map_json: &str, game_json: &str) -> String {
    format!("{:016x} {:016x}", of_bytes(map_json.as_bytes()), of_bytes(game_json.as_bytes()))
}

/// replay a log against the map and game files, checking every hash; the run at its end
pub fn replay(map_json: &str, game_json: &str, log: &str) -> Result<Sim> {
    let map: Map = serde_json::from_str(map_json).context("map.json")?;
    let layer: GameLayer = serde_json::from_str(game_json).context("game.json")?;
    Ok(resume(map, layer, &files(map_json, game_json), log)?.sim)
}

/// a log replayed against the map and game layer already read (`files` naming their files' bytes),
/// checking every hash: the run at the log's end, still recording (a loaded save goes on)
pub fn resume(map: impl Into<Arc<Map>>, layer: impl Into<Arc<GameLayer>>, files: &str, log: &str) -> Result<Recorder> {
    let mut lines = log.lines();
    if lines.next() != Some(HEADER) {
        bail!("not a sim log (first line is not {HEADER:?})");
    }
    let spec: Spec = serde_json::from_str(lines.next().and_then(|l| l.strip_prefix("spec ")).context("no spec line")?)?;
    let made = lines.next().and_then(|l| l.strip_prefix("files ")).context("no files line")?;
    if made != files {
        bail!("the log was made from other map or game files ({made}, these are {files})");
    }
    let mut rec = Recorder::of(map, layer, files.to_string(), spec)?;
    let mut pending: Vec<Command> = vec![];
    for l in lines {
        if let Some(rest) = l.strip_prefix("= ") {
            let (t, h) = rest.split_once(' ').context("hash line")?;
            let t: u64 = t.parse()?;
            while rec.sim.clock.tick < t {
                rec.step(&std::mem::take(&mut pending));
            }
            let got = format!("{:016x}", rec.sim.hash());
            if got != h {
                bail!("replay diverged at tick {t}: state hash {got}, the log has {h}");
            }
        } else if let Some(t) = l.strip_prefix("end ") {
            let t: u64 = t.trim().parse()?;
            while rec.sim.clock.tick < t {
                rec.step(&std::mem::take(&mut pending));
            }
        } else {
            let (t, c) = l.split_once(' ').context("command line")?;
            let t: u64 = t.parse()?;
            while rec.sim.clock.tick < t {
                rec.step(&std::mem::take(&mut pending));
            }
            pending.push(Command::parse(c)?);
        }
    }
    Ok(rec)
}
