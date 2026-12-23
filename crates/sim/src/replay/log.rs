use super::def;
use super::hash::of_bytes;
use crate::act::Command;
use crate::world::{Sim, Spec};
use anyhow::{bail, Context, Result};
use map::game::GameLayer;
use map::schema::Map;
use std::sync::Arc;

const HEADER: &str = "# sim log v2";
const LEGACY_HEADER: &str = "# sim log v1";

pub const SAVE_EXT: &str = "simlog";

pub struct Recorder {
    pub sim: Sim,
    pub lines: Vec<String>,
}

impl Recorder {
    pub fn new(map_json: &str, game_json: &str, spec: Spec) -> Result<Recorder> {
        let map: Map = serde_json::from_str(map_json).context("map.json")?;
        let layer: GameLayer = serde_json::from_str(game_json).context("game.json")?;
        Recorder::of(map, layer, files(map_json, game_json), spec)
    }

    pub fn of(map: impl Into<Arc<Map>>, layer: impl Into<Arc<GameLayer>>, files: String, spec: Spec) -> Result<Recorder> {
        let spec_json = serde_json::to_string(&spec)?;
        let spec: Spec = serde_json::from_str(&spec_json)?;
        let lines = vec![HEADER.to_string(), format!("spec {spec_json}"), format!("files {files}")];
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
        let spec_line = serde_json::to_string(&self.sim.spec)
            .ok()
            .map(|s| format!("spec {s}"));
        let mut t = self
            .lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                if i == 1 && l.starts_with("spec ") {
                    spec_line.as_deref().unwrap_or(l.as_str())
                } else {
                    l.as_str()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        t.push_str(&format!("\nend {}\n", self.sim.clock.tick));
        t
    }

    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        std::fs::write(path, self.text()).with_context(|| format!("writing {}", path.display()))
    }
}

pub fn slot(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    dir.join(format!("{name}.{SAVE_EXT}"))
}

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

pub fn files(map_json: &str, game_json: &str) -> String {
    format!("{:016x} {:016x}", of_bytes(map_json.as_bytes()), of_bytes(game_json.as_bytes()))
}

pub fn replay(map_json: &str, game_json: &str, log: &str) -> Result<Sim> {
    let map: Map = serde_json::from_str(map_json).context("map.json")?;
    let layer: GameLayer = serde_json::from_str(game_json).context("game.json")?;
    Ok(resume(map, layer, &files(map_json, game_json), log)?.sim)
}

pub fn resume(map: impl Into<Arc<Map>>, layer: impl Into<Arc<GameLayer>>, files: &str, log: &str) -> Result<Recorder> {
    run(map, layer, files, log, true)
}

pub fn reseal(map: impl Into<Arc<Map>>, layer: impl Into<Arc<GameLayer>>, files: &str, log: &str) -> Result<Recorder> {
    run(map, layer, files, log, false)
}

fn run(map: impl Into<Arc<Map>>, layer: impl Into<Arc<GameLayer>>, files: &str, log: &str, verify: bool) -> Result<Recorder> {
    let mut lines = log.lines();
    let legacy = match lines.next() {
        Some(HEADER) => false,
        Some(LEGACY_HEADER) => true,
        _ => bail!("not a sim log (unrecognized header)"),
    };
    let spec: Spec = serde_json::from_str(lines.next().and_then(|l| l.strip_prefix("spec ")).context("no spec line")?)?;
    let made = lines.next().and_then(|l| l.strip_prefix("files ")).context("no files line")?;
    if made != files {
        bail!("the log was made from other map or game files ({made}, these are {files})");
    }
    let mut rec = Recorder::of(map, layer, files.to_string(), spec)?;
    if legacy {
        rec.lines[0] = LEGACY_HEADER.to_string();
        rec.sim.legacy_households = true;
    }
    let mut pending: Vec<Command> = vec![];
    for l in lines {
        if let Some(rest) = l.strip_prefix("= ") {
            let (t, h) = rest.split_once(' ').context("hash line")?;
            let t: u64 = t.parse()?;
            while rec.sim.clock.tick < t {
                rec.step(&std::mem::take(&mut pending));
            }
            let got = format!("{:016x}", rec.sim.hash());
            if verify && got != h {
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
