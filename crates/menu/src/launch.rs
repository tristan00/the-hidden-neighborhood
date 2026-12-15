//! What the menu starts (GAM315): a build of the chosen square in the background (`mapmaker build
//! ... --progress`), its stage and per-source lines read as they come; a play run of a built place
//! (`mapview <build> --as KIND [--load SLOT]`); a sim scenario on it (`sim <build> --scenario`).
//! The places built (out/ and out/sites/, each holding game.json), their saves with play time, and
//! the species a place's game layer holds (its region's) are listed here too.

use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

/// a program beside the menu's own
pub fn exe(name: &str) -> Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
}

/// a program run in the background, its output lines gathered as they come
pub struct Run {
    pub title: String,
    child: Child,
    pub lines: Arc<Mutex<Vec<String>>>,
    pub done: Option<bool>,
    /// what the run makes (a build's folder)
    pub out: Option<PathBuf>,
}

fn gather(r: impl Read + Send + 'static, lines: Arc<Mutex<Vec<String>>>) {
    std::thread::spawn(move || {
        for l in BufReader::new(r).lines().map_while(Result::ok) {
            if let Ok(mut v) = lines.lock() {
                v.push(l);
            }
        }
    });
}

impl Run {
    pub fn start(title: &str, program: &str, args: &[String], out: Option<PathBuf>) -> Result<Run> {
        let mut child = Command::new(exe(program)?).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().with_context(|| format!("starting {program}"))?;
        let lines: Arc<Mutex<Vec<String>>> = Arc::default();
        if let Some(o) = child.stdout.take() {
            gather(o, lines.clone());
        }
        if let Some(e) = child.stderr.take() {
            gather(e, lines.clone());
        }
        Ok(Run { title: title.into(), child, lines, done: None, out })
    }
    /// whether it has ended, and well
    pub fn poll(&mut self) -> Option<bool> {
        if self.done.is_none() {
            self.done = self.child.try_wait().ok().flatten().map(|s| s.success());
        }
        self.done
    }
    /// stops a running background process cleanly
    pub fn cancel(&mut self) {
        if self.done.is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.done = Some(false);
            if let Ok(mut v) = self.lines.lock() {
                v.push("cancelled".into());
            }
        }
    }
    pub fn text(&self) -> Vec<String> {
        self.lines.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if self.done.is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// a build's progress from its lines: the stages ended (name, seconds) and each source's state
#[derive(Default, Debug, PartialEq)]
pub struct Progress {
    pub stages: Vec<(String, String)>,
    pub sources: BTreeMap<String, String>,
}

pub fn progress(lines: &[String]) -> Progress {
    let mut p = Progress::default();
    for l in lines {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w.as_slice() {
            ["stage", name, secs, ..] => p.stages.push((name.to_string(), secs.to_string())),
            ["source", id, status, ..] => {
                p.sources.insert(id.to_string(), status.to_string());
            }
            _ => {}
        }
    }
    p
}

/// the progress as lines: stages ended, sources by state, the failed ones named
pub fn summary(p: &Progress) -> Vec<String> {
    let mut out: Vec<String> = p.stages.iter().map(|(n, s)| format!("stage {n} done in {s}")).collect();
    let mut by: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (id, st) in &p.sources {
        by.entry(st.as_str()).or_default().push(id.as_str());
    }
    for (st, ids) in &by {
        out.push(format!("{} sources {st}", ids.len()));
    }
    if let Some(failed) = by.get("Failed") {
        out.push(format!("failed: {}", failed.join(", ")));
    }
    out
}

/// a built place
#[derive(Clone, Debug)]
pub struct Build {
    pub name: String,
    pub label: String,
    pub half_size: f64,
    pub dir: PathBuf,
}

/// capitalizes the first Unicode character and turns underscores into spaces
pub fn title_case(raw: &str) -> String {
    let clean = raw.trim().replace('_', " ");
    let mut chars = clean.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// strips a redundant internal site-code prefix like `"no_0006 (industrial), "` when a human label follows
fn clean_label(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some((head, tail)) = trimmed.split_once(", ") {
        if head.contains('_') && head.contains('(') && head.ends_with(')') && !tail.trim().is_empty() {
            return tail.trim();
        }
    }
    trimmed
}

impl Build {
    /// display label for the place selector: folder name plus clean place label when informative
    pub fn display_name(&self) -> String {
        let label = clean_label(&self.label);
        if label.is_empty() || label.eq_ignore_ascii_case(&self.name) {
            self.name.clone()
        } else {
            format!("{} — {label}", self.name)
        }
    }
}

/// extracts the leading `"meta":{...}` JSON object from a map.json prefix without reading the whole file
pub fn parse_meta_prefix(prefix: &str) -> Option<map::schema::Meta> {
    let key = prefix.find("\"meta\"")?;
    let rest = &prefix[key + 6..];
    let start = rest.find('{')?;
    let bytes = rest.as_bytes();
    let (mut depth, mut in_str, mut esc) = (0usize, false, false);
    for (idx, &b) in bytes.iter().enumerate().skip(start) {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return serde_json::from_str(&rest[start..=idx]).ok();
                }
            }
            _ => {}
        }
    }
    None
}

fn read_meta(map_json: &Path) -> Option<map::schema::Meta> {
    let mut f = std::fs::File::open(map_json).ok()?;
    let mut buf = vec![0u8; 8192];
    let n = f.read(&mut buf).ok()?;
    parse_meta_prefix(std::str::from_utf8(&buf[..n]).ok()?)
}

/// the places built under a folder and its sites/ folder
pub fn builds(out: &Path) -> Vec<Build> {
    let mut v = vec![];
    for dir in [out.to_path_buf(), out.join("sites")] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let map_path = p.join("map.json");
            if p.join("game.json").exists() && map_path.exists() {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let meta = read_meta(&map_path);
                let label = meta.as_ref().map(|m| m.label.trim().to_string()).unwrap_or_default();
                let half_size = meta.as_ref().map_or(0.0, |m| m.half_size);
                v.push(Build { name, label, half_size, dir: p });
            }
        }
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// a place's saves (slot name and play time in s), newest first
pub fn saves(build: &Path, folder: &str) -> Vec<(String, f64)> {
    let tick_s = 1.0 / sim::clock::def().ticks_per_s;
    sim::replay::log::slots(&build.join(folder))
        .unwrap_or_default()
        .into_iter()
        .map(|(name, path, _)| {
            let ticks: f64 = std::fs::read_to_string(&path).ok().and_then(|t| t.lines().rev().find_map(|l| l.strip_prefix("end ").and_then(|n| n.trim().parse().ok()))).unwrap_or(0.0);
            (name, ticks * tick_s)
        })
        .collect()
}

/// the species present in a place's game layer, after the person
pub fn species(build: &Path) -> Vec<String> {
    let mut v = vec![sim::mind::traits::PERSON.to_string()];
    let layer: Option<map::game::GameLayer> = std::fs::read_to_string(build.join("game.json")).ok().and_then(|s| serde_json::from_str(&s).ok());
    if let Some(l) = layer {
        v.extend(l.species.iter().filter(|s| s.present).map(|s| s.species.clone()));
    }
    v
}

/// the house number an address asks for that the geocoder's answer does not hold, if any: the
/// answer is then the street or the area, not the door
pub fn house_miss(address: &str, label: &str) -> Option<String> {
    let number = address.split(|c: char| c.is_whitespace() || c == ',').find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
    let found = label.split(|c: char| c.is_whitespace() || c == ',').any(|w| w.eq_ignore_ascii_case(number));
    (!found).then(|| number.to_string())
}
